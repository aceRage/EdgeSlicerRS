//! What a notification looks like to everybody but the phone it is for:
//! its text sealed with the phone's own key (RFC 8291, `aes128gcm`; the C++
//! application's WebPush.cpp `encrypt`), and beside it ids that tell nothing
//! of the printer (PushIds.cpp).

use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey},
    hmac,
    rand::SystemRandom,
};

use crate::{
    known::{agree, b64url, unb64url},
    settings::random,
};

/// Longer texts are cut before they come here: Apple and Google take 4096
/// bytes in all.
pub const MOST: usize = 2800;
/// The one record holds everything (RFC 8188).
const RECORD: u32 = 4096;

/// A phone's half: its public point and its secret, as it registered them.
pub fn is_auth(auth: &str) -> bool {
    unb64url(auth.trim_end_matches('=')).is_some_and(|auth| auth.len() == 16)
}

/// HKDF with SHA-256, for no more than one block of it.
fn hkdf<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> [u8; N] {
    let prk = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, salt), secret);
    let mut block = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, prk.as_ref()));
    for part in info {
        block.update(part);
    }
    block.update(&[1]);
    let mut out = [0; N];
    out.copy_from_slice(&block.sign().as_ref()[..N]);
    out
}

/// The body, from what both sides' keys gave together.
fn sealed(
    shared: &[u8],
    theirs: &[u8],
    ours: &[u8],
    auth: &[u8],
    salt: [u8; 16],
    text: &[u8],
) -> Option<Vec<u8>> {
    let secret: [u8; 32] = hkdf(auth, shared, &[b"WebPush: info\0", theirs, ours]);
    let key: [u8; 16] = hkdf(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"]);
    let nonce: [u8; 12] = hkdf(&salt, &secret, &[b"Content-Encoding: nonce\0"]);
    // 2: the last record, and nothing after it.
    let mut record = text.to_vec();
    record.push(2);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).ok()?);
    let nonce = Nonce::assume_unique_for_key(nonce);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut record)
        .ok()?;
    let mut body = salt.to_vec();
    body.extend(RECORD.to_be_bytes());
    body.push(u8::try_from(ours.len()).ok()?);
    body.extend(ours);
    body.extend(record);
    Some(body)
}

/// `text` for the phone with this key and secret, in base64url. A key pair
/// and a salt of its own each time: the same text twice is not the same.
pub fn seal(p256dh: &str, auth: &str, text: &str) -> Result<String, String> {
    let bad = || "The phone's key cannot be used.".to_owned();
    let theirs = unb64url(p256dh.trim_end_matches('=')).ok_or_else(bad)?;
    let auth = unb64url(auth.trim_end_matches('=')).ok_or_else(bad)?;
    if theirs.len() != 65 || theirs[0] != 4 || auth.len() != 16 {
        return Err(bad());
    }
    if text.len() > MOST {
        return Err("The notification is too long.".into());
    }
    let none = |_| "The system gave no random numbers.".to_owned();
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).map_err(none)?;
    let ours = own.compute_public_key().map_err(none)?;
    let salt = random::<16>()?;
    let body = agree(own, &theirs, |shared| {
        sealed(shared, &theirs, ours.as_ref(), &auth, salt, text.as_bytes())
    });
    Ok(b64url(&body.flatten().ok_or_else(bad)?))
}

/// Ids that go in the clear, made with a key of this hub's own: the same
/// printer has the same ones here and others elsewhere, and who knows its
/// serial number still cannot tell.
pub struct Ids(hmac::Key);

impl Ids {
    pub fn new(key: &[u8]) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, key))
    }

    fn mac(&self, parts: &[&str], most: usize) -> String {
        let tag = hmac::sign(&self.0, parts.join("\0").as_bytes());
        b64url(&tag.as_ref()[..most])
    }

    /// What a printer's notifications are grouped by.
    pub fn thread(&self, printer: &str) -> String {
        if printer.is_empty() {
            return String::new();
        }
        let id = self.mac(&["edgeslicer-push-thread-v1", printer], 12);
        format!("t{id}")
    }

    /// A newer one with the same id takes the older one's place.
    pub fn collapse(&self, printer: &str, kind: &str) -> String {
        self.mac(&["edgeslicer-push-collapse-v1", printer, kind], 18)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Appendix A of RFC 8291, from the shared secret on: `ring` makes its
    /// own key pairs and takes none.
    #[test]
    fn it_seals_as_the_standards_own_example() {
        let bytes = |text: &str| unb64url(text).unwrap();
        let salt = bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = sealed(
            &bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            &bytes(
                "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            ),
            &bytes(
                "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
            ),
            &bytes("BTBZMqHH6r4Tts7J_aSIgg"),
            salt,
            b"When I grow up, I want to be a watermelon",
        );
        assert_eq!(
            b64url(&body.unwrap()),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    /// Opens what was sealed for a phone, as the phone does. For one
    /// message: `ring` lets a key agree once.
    pub(crate) fn opened(
        own: EphemeralPrivateKey,
        point: &[u8],
        auth: &[u8],
        body: &str,
    ) -> Option<String> {
        let body = unb64url(body)?;
        let (salt, rest) = body.split_at(16);
        let (theirs, record) = rest[5..].split_at(65);
        let mut record = record.to_vec();
        agree(own, theirs, |shared| {
            let secret: [u8; 32] = hkdf(auth, shared, &[b"WebPush: info\0", point, theirs]);
            let key: [u8; 16] = hkdf(salt, &secret, &[b"Content-Encoding: aes128gcm\0"]);
            let nonce: [u8; 12] = hkdf(salt, &secret, &[b"Content-Encoding: nonce\0"]);
            let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).ok()?);
            let nonce = Nonce::assume_unique_for_key(nonce);
            let text = key.open_in_place(nonce, Aad::empty(), &mut record).ok()?;
            String::from_utf8(text.strip_suffix(&[2])?.to_vec()).ok()
        })?
    }

    #[test]
    fn only_the_phone_it_is_for_reads_it() {
        let own = || EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
        let (mine, other) = (own(), own());
        let point = mine.compute_public_key().unwrap();
        let (key, auth) = (b64url(point.as_ref()), [7; 16]);
        let one = seal(&key, &b64url(&auth), "done").unwrap();
        let two = seal(&key, &b64url(&auth), "done").unwrap();
        assert_ne!(one, two);
        let read = opened(mine, point.as_ref(), &auth, &one);
        assert_eq!(read.as_deref(), Some("done"));
        assert_eq!(opened(other, point.as_ref(), &auth, &two), None);
        assert!(seal(&key, "AAAA", "done").is_err());
        assert!(seal(&key[..80], &b64url(&auth), "done").is_err());
        assert!(seal(&key, &b64url(&auth), &"x".repeat(MOST + 1)).is_err());
    }

    /// Worked out with Python's `hmac` and `base64`.
    #[test]
    fn the_ids_are_the_references() {
        let ids = Ids::new(&[0x11; 32]);
        assert_eq!(ids.thread("printer-1"), THREAD);
        assert_eq!(ids.collapse("printer-1", "paused"), COLLAPSE);
        assert_eq!(ids.thread(""), "");
        assert_ne!(ids.collapse("a", "bc"), ids.collapse("ab", "c"));
    }

    const THREAD: &str = "tQZxetGB-MC8ZgPxM";
    const COLLAPSE: &str = "mZP2khpGwtujQyxcmFhdyGR8";
}
