//! Phones that were paired before and may come back by themselves, by the
//! key they proved to hold (HubPairingReconnect.cpp, section 4 of the
//! reference's docs/hub_lan_discovery.md). Only public keys are kept.
//!
//! The proof is by key agreement and not by a signature, because the key an
//! Android phone keeps for it cannot sign: the hub makes a key for this one
//! question, both sides work out the same secret, and the phone returns a
//! MAC made with it over all that was exchanged.

use std::net::IpAddr;

use ring::{
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    hkdf, hmac,
    rand::SystemRandom,
};
use serde_json::{Value, json};

/// The phones remembered; the one seen longest ago goes first.
const MOST: usize = 64;
/// The questions open at once, and how long one is.
const CHALLENGES: usize = 16;
/// Of one address.
const FROM_ONE: usize = 4;
pub const CHALLENGE_MS: i64 = 60_000;
const PURPOSE: &[u8] = b"edgeslicer-hub-reconnect-v1";

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding (RFC 4648, section 5).
pub fn b64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let whole = part
            .iter()
            .fold(0u32, |whole, b| (whole << 8) | u32::from(*b))
            << (8 * (3 - part.len()));
        for at in 0..=part.len() {
            out.push(char::from(DIGITS[(whole >> (18 - 6 * at)) as usize & 63]));
        }
    }
    out
}

/// The same back; None for a digit it has not, or bits left over.
pub fn unb64url(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for part in text.as_bytes().chunks(4) {
        let mut whole = 0u32;
        for byte in part {
            whole = (whole << 6) | DIGITS.iter().position(|d| d == byte)? as u32;
        }
        whole <<= 6 * (4 - part.len());
        let bytes = whole.to_be_bytes();
        out.extend_from_slice(&bytes[1..part.len()]);
        if bytes[part.len()..].iter().any(|b| *b != 0) {
            return None;
        }
    }
    Some(out)
}

/// What a phone's key and the hub's give together, handed to `then`.
pub fn agree<R>(
    own: EphemeralPrivateKey,
    other: &[u8],
    then: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    agree_ephemeral(own, &UnparsedPublicKey::new(&ECDH_P256, other), then).ok()
}

/// Whether it is a point of P-256, whole, as a phone sends its key.
pub fn is_key(key: &str) -> bool {
    let Some(point) = unb64url(key).filter(|p| p.len() == 65 && p[0] == 4) else {
        return false;
    };
    EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new())
        .is_ok_and(|own| agree(own, &point, |_| ()).is_some())
}

/// What the two sides exchanged, all of which the proof covers.
pub struct Exchange<'a> {
    pub nonce: &'a str,
    pub secret: &'a str,
    pub key: &'a str,
    pub hub_key: &'a str,
    pub hubid: &'a str,
}

struct Bytes32;

impl hkdf::KeyType for Bytes32 {
    fn len(&self) -> usize {
        32
    }
}

fn mac(shared: &[u8], of: &Exchange) -> Option<(hmac::Key, Vec<u8>)> {
    let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, &unb64url(of.nonce)?);
    let mut key = [0; 32];
    (salt.extract(shared).expand(&[PURPOSE], Bytes32))
        .and_then(|okm| okm.fill(&mut key))
        .ok()?;
    let mut message = PURPOSE.to_vec();
    for part in [of.nonce, of.secret, of.key, of.hub_key, of.hubid] {
        message.push(0);
        message.extend_from_slice(part.as_bytes());
    }
    Some((hmac::Key::new(hmac::HMAC_SHA256, &key), message))
}

/// Whether `proof` is that of whoever shares `shared` with the hub.
fn proves(shared: &[u8], of: &Exchange, proof: &str) -> bool {
    match (mac(shared, of), unb64url(proof)) {
        (Some((key, message)), Some(proof)) => hmac::verify(&key, &message, &proof).is_ok(),
        _ => false,
    }
}

struct Challenge {
    from: IpAddr,
    nonce: String,
    hub_key: String,
    own: EphemeralPrivateKey,
    until: i64,
}

/// The questions open. Each is good for one answer.
#[derive(Default)]
pub struct Challenges(Vec<Challenge>);

impl Challenges {
    /// Another for `from`: its nonce and the hub's key for it. Whoever has
    /// the most open loses the oldest; of several with as many it is the
    /// asker, or else the one whose question is the oldest.
    pub fn issue(&mut self, from: IpAddr, now: i64) -> Option<(String, String)> {
        let own = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).ok()?;
        let hub_key = b64url(own.compute_public_key().ok()?.as_ref());
        let nonce = b64url(&crate::settings::random::<32>().ok()?);
        self.0.retain(|c| c.until > now);
        let held = |of: IpAddr| self.0.iter().filter(|c| c.from == of).count();
        let most = self.0.iter().map(|c| held(c.from)).max().unwrap_or(0);
        let gives_way =
            if held(from) >= FROM_ONE || (self.0.len() >= CHALLENGES && held(from) == most) {
                self.0.iter().position(|c| c.from == from)
            } else if self.0.len() >= CHALLENGES {
                self.0.iter().position(|c| held(c.from) == most)
            } else {
                None
            };
        if let Some(at) = gives_way {
            self.0.remove(at);
        }
        self.0.push(Challenge {
            from,
            nonce: nonce.clone(),
            hub_key: hub_key.clone(),
            own,
            until: now + CHALLENGE_MS,
        });
        Some((nonce, hub_key))
    }

    /// Whether the phone holding `key` answered the question `nonce`. The
    /// question is spent whatever comes of it.
    pub fn answered(
        &mut self,
        nonce: &str,
        key: &str,
        proof: &str,
        secret: &str,
        hubid: &str,
        now: i64,
    ) -> bool {
        let Some(at) = self.0.iter().position(|c| c.nonce == nonce) else {
            return false;
        };
        let asked = self.0.remove(at);
        let Some(point) = unb64url(key).filter(|_| asked.until > now) else {
            return false;
        };
        let exchange = Exchange {
            nonce: &asked.nonce,
            secret,
            key,
            hub_key: &asked.hub_key,
            hubid,
        };
        agree(asked.own, &point, |shared| proves(shared, &exchange, proof)).unwrap_or(false)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub key: String,
    pub label: String,
    /// Unix milliseconds.
    pub added: i64,
    pub seen: i64,
}

#[derive(Default)]
pub struct KnownDevices(Vec<Known>);

impl KnownDevices {
    pub fn read(kept: &Value) -> Self {
        let each = kept.as_array().into_iter().flatten().take(MOST);
        Self(
            each.filter_map(|one| {
                let key = one["key"].as_str()?;
                is_key(key).then(|| Known {
                    key: key.to_owned(),
                    label: crate::pairing::device_name(one["label"].as_str().unwrap_or_default()),
                    added: one["added"].as_i64().unwrap_or(0),
                    seen: one["seen"].as_i64().unwrap_or(0),
                })
            })
            .collect(),
        )
    }

    pub fn kept(&self) -> Value {
        let one =
            |k: &Known| json!({ "key": k.key, "label": k.label, "added": k.added, "seen": k.seen });
        self.0.iter().map(one).collect()
    }

    pub fn all(&self) -> &[Known] {
        &self.0
    }

    pub fn find(&self, key: &str) -> Option<&Known> {
        self.0.iter().find(|known| known.key == key)
    }

    /// Remembers it, or what it calls itself now; the label it has then.
    pub fn remember(&mut self, key: &str, label: Option<&str>, now: i64) -> String {
        let label = label.map(crate::pairing::device_name);
        if let Some(known) = self.0.iter_mut().find(|known| known.key == key) {
            known.seen = now;
            if let Some(label) = label {
                known.label = label;
            }
            return known.label.clone();
        }
        if self.0.len() >= MOST
            && let Some(oldest) = (0..self.0.len()).min_by_key(|at| self.0[*at].seen)
        {
            self.0.remove(oldest);
        }
        let label = label.unwrap_or_else(|| crate::pairing::device_name(""));
        self.0.push(Known {
            key: key.to_owned(),
            label: label.clone(),
            added: now,
            seen: now,
        });
        label
    }

    pub fn touch(&mut self, key: &str, now: i64) {
        if let Some(known) = self.0.iter_mut().find(|known| known.key == key) {
            known.seen = now;
        }
    }

    pub fn forget(&mut self, key: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|known| known.key != key);
        self.0.len() != before
    }

    pub fn forget_all(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A phone: its key, and how it answers a question.
    pub(crate) struct Phone {
        pub key: String,
        own: EphemeralPrivateKey,
    }

    impl Phone {
        pub(crate) fn new() -> Self {
            let own = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
            Self {
                key: b64url(own.compute_public_key().unwrap().as_ref()),
                own,
            }
        }

        pub(crate) fn proof(self, nonce: &str, hub_key: &str, secret: &str, hubid: &str) -> String {
            let exchange = Exchange {
                nonce,
                secret,
                key: &self.key,
                hub_key,
                hubid,
            };
            agree(self.own, &unb64url(hub_key).unwrap(), |shared| {
                let (key, message) = mac(shared, &exchange).unwrap();
                b64url(hmac::sign(&key, &message).as_ref())
            })
            .unwrap()
        }
    }

    pub(crate) const SECRET: &str = "oKGio6SlpqeoqaqrrK2ur7CxsrO0tba3uLm6u7y9vr8";

    #[test]
    fn base64url_goes_both_ways() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg"),
            (b"fo", "Zm8"),
            (b"foo", "Zm9v"),
            (&[0xfb, 0xff, 0xfe], "-__-"),
        ] {
            assert_eq!(b64url(bytes), text);
            assert_eq!(unb64url(text).as_deref(), Some(bytes));
        }
        for bad in ["A", "Zh", "Z+==", "Zm9v!"] {
            assert_eq!(unb64url(bad), None, "{bad}");
        }
    }

    /// The vector shared with the apps (section 4.4 of the document).
    #[test]
    fn the_proof_is_the_one_the_apps_make() {
        let shared: Vec<u8> = "4fe243908f378aa1c2a69538822e6ed908c3225d8692575507c649901245150a"
            .as_bytes()
            .chunks(2)
            .map(|two| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap())
            .collect();
        let exchange = |hubid| Exchange {
            nonce: "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVpbXF1eX2A",
            secret: SECRET,
            key: "BFFcPW6545a5BNP-yn9U_c0MwemXvzddylFa0KbDtANfRTa-OlDzGPv5pUdZAqIhUCvvDVfgjFOyzApW8X2fk1Q",
            hub_key: "BB8UAUa_sbJR-E9N2-DUzc_Xev2YSpUg41eUAh-DErue7JlaCLH6dwTfPcwLUKlmUmP7dxH5X5-KRJxQluR8iSs",
            hubid,
        };
        let proof = "LmbKixwEBl164as0ZnMH_6RvU2y3M6K1g05nxAdrAaw";
        assert!(is_key(exchange("").key) && is_key(exchange("").hub_key));
        assert!(proves(&shared, &exchange("0123456789abcdef"), proof));
        assert!(!proves(&shared, &exchange("0123456789abcdee"), proof));
        assert!(!proves(&shared[1..], &exchange("0123456789abcdef"), proof));
    }

    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

    #[test]
    fn a_question_is_good_for_one_answer_in_its_time() {
        let mut open = Challenges::default();
        let ask = |open: &mut Challenges| open.issue(HERE, 1000).unwrap();
        let (nonce, hub_key) = ask(&mut open);
        let phone = Phone::new();
        let key = phone.key.clone();
        let proof = phone.proof(&nonce, &hub_key, SECRET, "id");
        assert!(open.answered(&nonce, &key, &proof, SECRET, "id", 2000));
        assert!(!open.answered(&nonce, &key, &proof, SECRET, "id", 2000));

        // Another request's secret, and too late.
        for (secret, now) in [("other", 2000), (SECRET, 1000 + CHALLENGE_MS)] {
            let (nonce, hub_key) = ask(&mut open);
            let phone = Phone::new();
            let key = phone.key.clone();
            let proof = phone.proof(&nonce, &hub_key, SECRET, "id");
            assert!(!open.answered(&nonce, &key, &proof, secret, "id", now));
        }
        for _ in 0..40 {
            ask(&mut open);
        }
        assert_eq!(open.0.len(), FROM_ONE);
    }

    #[test]
    fn nobody_pushes_out_the_question_of_another() {
        let mut open = Challenges::default();
        let (nonce, _) = open.issue(HERE, 1000).unwrap();
        for n in 0..100u8 {
            let stranger = IpAddr::from([192, 0, 2, 10 + n % 5]);
            open.issue(stranger, 1000).unwrap();
        }
        assert_eq!(open.0.len(), CHALLENGES);
        assert!(open.0.iter().any(|c| c.nonce == nonce));
    }

    #[test]
    fn of_many_addresses_with_one_question_each_the_oldest_gives_way() {
        let mut open = Challenges::default();
        let stranger = |n: u8| IpAddr::from([192, 0, 2, 10 + n]);
        for n in 0..15 {
            open.issue(stranger(n), 1000).unwrap();
        }
        let (nonce, _) = open.issue(HERE, 1000).unwrap();
        // Another 15 addresses, and those that are there again.
        for n in 15..30 {
            open.issue(stranger(n), 1000).unwrap();
            open.issue(stranger(n), 1000).unwrap();
            assert!(open.0.iter().any(|c| c.nonce == nonce), "{n}");
        }
        assert_eq!(open.0.len(), CHALLENGES);
    }

    #[test]
    fn the_list_stays_short_and_forgets_the_longest_unseen() {
        let mut known = KnownDevices::default();
        for at in 0..MOST as i64 {
            known.remember(&format!("k{at}"), Some("Phone"), 100 + at);
        }
        known.touch("k0", 9999);
        assert_eq!(known.remember("new", None, 10_000), "Unknown device");
        assert_eq!(known.all().len(), MOST);
        assert!(known.find("k0").is_some() && known.find("k1").is_none());
        assert_eq!(known.remember("new", Some("Pixel\u{202e} 9"), 1), "Pixel 9");
        assert_eq!(known.remember("new", None, 1), "Pixel 9");
        assert!(known.forget("new") && !known.forget("new"));
    }

    #[test]
    fn a_key_is_a_point_of_the_curve() {
        let key = Phone::new().key;
        assert!(is_key(&key));
        let mut off = unb64url(&key).unwrap();
        off[64] ^= 1;
        assert!(!is_key(&b64url(&off)));
        assert!(!is_key(&key[..80]) && !is_key("") && !is_key("!"));
    }
}
