//! A phone on this network asking to be paired without a QR code, and the
//! person at the computer allowing it (HubPairing.cpp, section 3 of the
//! reference's docs/hub_lan_discovery.md): what such a request is, how
//! many there may be, and that its answer is handed over once.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
};

use crate::settings::{hex, random};

/// An unanswered request is refused after this.
const PROMPT_MS: i64 = 120_000;
/// A decided one waits this long for the phone to ask.
const KEPT_MS: i64 = 60_000;
const WINDOW_MS: i64 = 600_000;
const PER_ADDRESS: usize = 5;
const FROM_ALL: usize = 20;
const ADDRESSES: usize = 256;

/// Characters that are not seen or turn others round.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{fffd}' | '\u{e0000}'..='\u{e0fff}')
}

/// `text` as a person reads it: nothing unseen, single spaces, at most 40
/// characters (`sanitize_device_name`).
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in (text.chars().take(512).collect::<String>())
        .split(|c: char| c.is_whitespace())
        .map(|word| word.chars().filter(|c| !unseen(*c)).collect::<String>())
        .filter(|word| !word.is_empty())
    {
        let room = 40usize.saturating_sub(count + usize::from(count > 0));
        if room == 0 {
            break;
        }
        if count > 0 {
            out.push(' ');
            count += 1;
        }
        out.extend(word.chars().take(room));
        count += word.chars().count().min(room);
    }
    out
}

/// What a phone calls itself, made safe to show.
pub fn device_name(said: &str) -> String {
    let name = clean(said);
    if name.is_empty() {
        "Unknown device".into()
    } else {
        name
    }
}

/// Compares two secrets in the same time wherever they differ. An empty
/// one matches nothing.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let differs = a.iter().zip(b).fold(0, |sum, (a, b)| sum | (a ^ b));
    !a.is_empty() && a.len() == b.len() && std::hint::black_box(differs) == 0
}

/// The secret a phone makes for its request: 32 to 128 of base64url.
pub fn is_secret(text: &str) -> bool {
    (32..=128).contains(&text.len())
        && (text.bytes()).all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// An address of the network at home: a private or a link-local one.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .is_some_and(|ip: Ipv4Addr| ip.is_private() || ip.is_link_local()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Pending,
    Approved,
    Denied,
    Expired,
}

struct Record {
    id: String,
    secret: String,
    device: String,
    ip: IpAddr,
    code: String,
    until: i64,
    state: State,
    decided: i64,
}

/// What the person is asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub id: String,
    pub device: String,
    pub ip: String,
    /// The same six digits the phone shows.
    pub code: String,
    pub expires_in: i64,
}

#[derive(Debug, PartialEq)]
pub enum Created {
    Yes {
        id: String,
        code: String,
    },
    /// Another request waits for the person; the milliseconds until it is over.
    Busy(i64),
    TooMany(i64),
    /// No random numbers.
    Failed,
}

#[derive(Default)]
pub struct Requests {
    records: Vec<Record>,
    by_address: HashMap<IpAddr, Vec<i64>>,
    from_all: Vec<i64>,
    from_known: Vec<i64>,
}

/// Six digits, each code as likely as the next.
fn code() -> Option<String> {
    (0..64).find_map(|_| {
        let number = u32::from_be_bytes(random::<4>().ok()?);
        (number < 4_000_000_000).then(|| format!("{:06}", number % 1_000_000))
    })
}

impl Requests {
    fn expire(&mut self, now: i64) {
        for record in &mut self.records {
            if record.state == State::Pending && now >= record.until {
                (record.state, record.decided) = (State::Expired, now);
            }
        }
        self.records
            .retain(|r| r.state == State::Pending || now - r.decided < KEPT_MS);
        self.from_all.retain(|at| now - at < WINDOW_MS);
        self.from_known.retain(|at| now - at < WINDOW_MS);
        self.by_address.retain(|_, stamps| {
            stamps.retain(|at| now - at < WINDOW_MS);
            !stamps.is_empty()
        });
    }

    /// A request of `device` at `ip`; `known` when it proved to be a phone
    /// paired before, which needs nobody's word.
    pub fn create(
        &mut self,
        ip: IpAddr,
        device: &str,
        secret: &str,
        known: bool,
        now: i64,
    ) -> Created {
        self.expire(now);
        let wait = |stamps: &[i64]| (WINDOW_MS - (now - stamps[0])).max(1000);
        // Strangers' requests are no reason to turn away a phone that
        // proved its key; those of such phones are counted by themselves.
        if known {
            if self.from_known.len() >= FROM_ALL {
                return Created::TooMany(wait(&self.from_known));
            }
            self.from_known.push(now);
            return self.make(ip, device, secret, true, now);
        }
        if let Some(mine) = self.by_address.get(&ip)
            && mine.len() >= PER_ADDRESS
        {
            return Created::TooMany(wait(mine));
        }
        if self.from_all.len() >= FROM_ALL {
            return Created::TooMany(wait(&self.from_all));
        }
        if self.by_address.len() >= ADDRESSES && !self.by_address.contains_key(&ip) {
            return Created::TooMany(WINDOW_MS);
        }
        self.by_address.entry(ip).or_default().push(now);
        if let Some(asked) = self.records.iter().find(|r| r.state == State::Pending) {
            return Created::Busy((asked.until - now).max(1000));
        }
        // Only what the person is asked about counts for everybody.
        self.from_all.push(now);
        self.make(ip, device, secret, false, now)
    }

    fn make(&mut self, ip: IpAddr, device: &str, secret: &str, known: bool, now: i64) -> Created {
        let (Ok(id), Some(code)) = (random::<16>(), code()) else {
            return Created::Failed;
        };
        let id = hex(&id);
        self.records.push(Record {
            id: id.clone(),
            secret: secret.to_owned(),
            device: device_name(device),
            ip,
            code: code.clone(),
            until: now + PROMPT_MS,
            state: if known {
                State::Approved
            } else {
                State::Pending
            },
            decided: now,
        });
        Created::Yes { id, code }
    }

    /// The one with that id and that secret, looked for in the same time
    /// wherever it is.
    fn find(&self, id: &str, secret: &str) -> Option<usize> {
        let mut found = None;
        for (at, record) in self.records.iter().enumerate() {
            if same(&record.id, id) & same(&record.secret, secret) {
                found = Some(at);
            }
        }
        found
    }

    /// What became of it, and how long is left. A decision is told once.
    pub fn poll(&mut self, id: &str, secret: &str, now: i64) -> Option<(State, i64)> {
        self.expire(now);
        let at = self.find(id, secret)?;
        let state = self.records[at].state;
        if state == State::Pending {
            return Some((state, self.records[at].until - now));
        }
        self.records.remove(at);
        Some((state, 0))
    }

    /// The phone gave up.
    pub fn cancel(&mut self, id: &str, secret: &str, now: i64) -> bool {
        self.expire(now);
        self.find(id, secret)
            .map(|at| self.records.remove(at))
            .is_some()
    }

    /// The person's word on it; false when it is not waiting any more.
    pub fn decide(&mut self, id: &str, allow: bool, now: i64) -> bool {
        self.expire(now);
        let waiting = |r: &&mut Record| r.id == id && r.state == State::Pending;
        let Some(record) = self.records.iter_mut().find(waiting) else {
            return false;
        };
        record.state = if allow {
            State::Approved
        } else {
            State::Denied
        };
        record.decided = now;
        true
    }

    pub fn pending(&mut self, now: i64) -> Option<Pending> {
        self.expire(now);
        let record = self.records.iter().find(|r| r.state == State::Pending)?;
        Some(Pending {
            id: record.id.clone(),
            device: record.device.clone(),
            ip: record.ip.to_string(),
            code: record.code.clone(),
            expires_in: (record.until - now + 999) / 1000,
        })
    }

    /// All of them, when the link changes or phones are shut out.
    pub fn drop_all(&mut self) {
        self.records.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "oKGio6SlpqeoqaqrrK2ur7CxsrO0tba3uLm6u7y9vr8";
    const OTHER: &str = "pKGio6SlpqeoqaqrrK2ur7CxsrO0tba3uLm6u7y9vr8";

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([192, 0, 2, last])
    }

    fn made(requests: &mut Requests, now: i64) -> String {
        match requests.create(ip(1), "Pixel 8", SECRET, false, now) {
            Created::Yes { id, code } => {
                assert!(id.len() == 32 && code.len() == 6);
                id
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_allowed_request_is_handed_over_once() {
        let mut requests = Requests::default();
        let id = made(&mut requests, 0);
        assert_eq!(
            requests.poll(&id, SECRET, 5000),
            Some((State::Pending, 115_000))
        );
        assert_eq!(requests.poll(&id, OTHER, 5000), None);
        let asked = requests.pending(5000).unwrap();
        assert_eq!((asked.device.as_str(), asked.expires_in), ("Pixel 8", 115));
        assert!(requests.decide(&id, true, 6000));
        assert!(!requests.decide(&id, false, 6000), "decided once");
        assert_eq!(requests.poll(&id, SECRET, 7000), Some((State::Approved, 0)));
        assert_eq!(requests.poll(&id, SECRET, 7000), None);
    }

    #[test]
    fn a_request_nobody_answers_is_refused_and_forgotten() {
        let mut requests = Requests::default();
        let id = made(&mut requests, 0);
        assert!(!requests.decide(&id, true, PROMPT_MS), "too late");
        assert_eq!(
            requests.poll(&id, SECRET, PROMPT_MS),
            Some((State::Expired, 0))
        );
        let id = made(&mut requests, 200_000);
        assert!(requests.decide(&id, false, 200_000));
        assert_eq!(requests.poll(&id, SECRET, 200_000 + KEPT_MS), None);
        assert!(requests.records.is_empty());
        let id = made(&mut requests, 300_000);
        assert!(!requests.cancel(&id, OTHER, 300_000));
        assert!(requests.cancel(&id, SECRET, 300_000) && requests.pending(300_000).is_none());
    }

    #[test]
    fn one_is_asked_at_a_time_and_only_so_many_may_ask() {
        let mut requests = Requests::default();
        made(&mut requests, 0);
        assert_eq!(
            requests.create(ip(2), "x", OTHER, false, 1000),
            Created::Busy(119_000)
        );
        // One paired before waits for nobody.
        let known = requests.create(ip(2), "x", OTHER, true, 1000);
        assert!(matches!(known, Created::Yes { .. }));
        for _ in 0..4 {
            requests.create(ip(2), "x", OTHER, false, 2000);
        }
        assert_eq!(
            requests.create(ip(2), "x", OTHER, false, 3000),
            Created::TooMany(WINDOW_MS - 2000)
        );
        // Twenty the person was asked about, one after another.
        requests.drop_all();
        for last in 10..29 {
            let made = requests.create(ip(last), "x", OTHER, false, 3000);
            assert!(matches!(made, Created::Yes { .. }), "{last}: {made:?}");
            requests.drop_all();
        }
        assert!(matches!(
            requests.create(ip(99), "x", OTHER, false, 3000),
            Created::TooMany(_)
        ));
        assert!(matches!(
            requests.create(ip(99), "x", OTHER, true, 3000),
            Created::Yes { .. }
        ));
        assert!(matches!(
            requests.create(ip(2), "x", OTHER, false, 3000 + WINDOW_MS),
            Created::Yes { .. }
        ));
    }

    #[test]
    fn names_are_made_safe_to_show() {
        for (said, shown) in [
            ("  Ace's\t phone \n", "Ace's phone"),
            ("a\u{202e}b\u{200b}c\u{7}", "abc"),
            ("", "Unknown device"),
            ("\u{2066}\u{feff}", "Unknown device"),
            ("手机 9", "手机 9"),
        ] {
            assert_eq!(device_name(said), shown);
        }
        let long = "abcdefghi ".repeat(20);
        assert_eq!(device_name(&long).chars().count(), 39);
        assert_eq!(device_name(&"x".repeat(900)).len(), 40);
    }

    #[test]
    fn secrets_and_addresses() {
        assert!(is_secret(SECRET) && !is_secret(&SECRET[..31]) && !is_secret(&"é".repeat(20)));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab") && !same("", ""));
        for (text, private) in [
            ("192.168.1.4", true),
            ("10.0.0.1", true),
            ("172.31.0.1", true),
            ("169.254.3.4", true),
            ("172.32.0.1", false),
            ("127.0.0.1", false),
            ("8.8.8.8", false),
            ("100.64.0.1", false),
            ("::ffff:192.168.1.4", true),
            ("::1", false),
        ] {
            assert_eq!(is_private(text.parse().unwrap()), private, "{text}");
        }
    }
}
