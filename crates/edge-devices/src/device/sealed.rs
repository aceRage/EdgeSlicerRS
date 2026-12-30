//! The picture of a cloud U1's camera: the printer puts it, encrypted, at
//! an https address it names, and says what opens it.
//!
//! As Snapmaker's bundled page opens it (the facts, none of its code): the
//! key and the first block are PBKDF2-HMAC-SHA256 of the serial and the
//! answer's `pw`, with `salt` (hex) and `iterations`, 32 and 16 bytes of
//! it; the picture is AES-256-CBC with PKCS#7 padding, after 16 bytes that
//! are not used. A printer that names no `pw` has older firmware, whose
//! pictures the page opens with a constant of its own; that is not here,
//! and such a picture is refused.

use std::num::NonZeroU32;

use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use serde_json::Value;

use crate::hosts::PICTURE_LIMIT;

/// Where a sealed picture is and what opens it.
#[derive(Clone, PartialEq)]
pub struct Sealed {
    url: String,
    key: [u8; 32],
    first: [u8; 16],
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Neither the key nor the address, which lets anyone fetch it.
        f.write_str("Sealed")
    }
}

/// More rounds than any answer has use for would hold the page up.
const MOST_ROUNDS: u32 = 1_000_000;

fn bytes_of(hex: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = (hex.chars())
        .map(|c| c.to_digit(16).map(|digit| digit as u8))
        .collect();
    let digits = digits.filter(|digits| !digits.is_empty() && digits.len() % 2 == 0)?;
    Some(digits.chunks(2).map(|two| two[0] << 4 | two[1]).collect())
}

impl Sealed {
    /// From the answer of `camera.start_monitor`.
    pub fn read(answer: &Value, serial: &str) -> Result<Sealed, String> {
        let url = answer["url"].as_str().unwrap_or_default();
        let fit = url::Url::parse(url).is_ok_and(|url| {
            (url.scheme() == "https" || (crate::MOCKED && url.host_str() == Some("127.0.0.1")))
                && url.username().is_empty()
                && url.password().is_none()
        });
        if !fit {
            return Err(
                "The printer named no picture of its camera that this app can fetch.".into(),
            );
        }
        let rounds = match &answer["iterations"] {
            Value::String(rounds) => rounds.parse().ok(),
            rounds => rounds
                .as_u64()
                .and_then(|rounds| u32::try_from(rounds).ok()),
        };
        let password = answer["pw"].as_str().filter(|pw| !pw.is_empty());
        let salt = answer["salt"].as_str().and_then(bytes_of);
        let rounds = rounds.filter(|rounds| *rounds <= MOST_ROUNDS);
        let (Some(password), Some(salt), Some(rounds)) =
            (password, salt, rounds.and_then(NonZeroU32::new))
        else {
            return Err("The printer sends its camera's picture encrypted without saying how to read it (older firmware), which this app cannot read.".into());
        };
        let mut out = [0; 48];
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            rounds,
            &salt,
            format!("{serial}{password}").as_bytes(),
            &mut out,
        );
        let (mut key, mut first) = ([0; 32], [0; 16]);
        key.copy_from_slice(&out[..32]);
        first.copy_from_slice(&out[32..]);
        Ok(Sealed {
            url: url.to_owned(),
            key,
            first,
        })
    }

    /// The picture's bytes, opened.
    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        cbc::Decryptor::<aes::Aes256>::new(&self.key.into(), &self.first.into())
            .decrypt_padded_vec::<Pkcs7>(sealed.get(16..)?)
            .ok()
    }

    /// Fetched and opened, or the status it was refused with. Nothing of the
    /// account goes with the question.
    pub fn fetch(&self, timeouts: crate::hosts::Timeouts) -> Result<(u16, Vec<u8>), String> {
        let agent = crate::test_mode::agent(
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .user_agent("EdgeSlicerRS")
                .timeout_connect(Some(timeouts.connect))
                .timeout_global(Some(timeouts.ask))
                .build(),
        );
        let gone = |_| "The camera's picture could not be fetched.".to_owned();
        let mut answer = agent.get(&self.url).call().map_err(gone)?;
        let status = answer.status().as_u16();
        let body = (answer.body_mut().with_config())
            .limit(PICTURE_LIMIT as u64)
            .read_to_vec()
            .map_err(gone)?;
        if status != 200 {
            return Ok((status, Vec::new()));
        }
        let open = (self.open(&body)).ok_or("The camera's picture could not be decrypted.")?;
        Ok((200, open))
    }
}

#[cfg(test)]
pub mod tests {
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use serde_json::json;

    use super::*;

    /// As the printer seals one.
    pub fn seal(plain: &[u8], sealed: &Sealed) -> Vec<u8> {
        let mut out = vec![7; 16];
        out.extend(
            cbc::Encryptor::<aes::Aes256>::new(&sealed.key.into(), &sealed.first.into())
                .encrypt_padded_vec::<Pkcs7>(plain),
        );
        out
    }

    fn answer() -> Value {
        json!({
            "url": "https://pictures.example.com/monitor.jpg.enc?sign=abc",
            "pw": "word", "salt": "73616c74", "iterations": 4096,
        })
    }

    #[test]
    fn the_key_is_made_of_the_serial_and_the_password() {
        // PBKDF2-HMAC-SHA256("password", "salt", 4096), its published
        // vector: c5e478d5 9288c841 aa530db6 845c4c8d 962893a0 01ce4e11
        // a4963873 aa98134a; here "pass" is the serial.
        let sealed = Sealed::read(&answer(), "pass").unwrap();
        assert_eq!(sealed.key[..4], [0xc5, 0xe4, 0x78, 0xd5]);
        assert_eq!(sealed.key[28..], [0xaa, 0x98, 0x13, 0x4a]);
        let shown = format!("{sealed:?}");
        assert_eq!(shown, "Sealed");
        let other = Sealed::read(&answer(), "other").unwrap();
        let closed = seal(b"a picture", &sealed);
        assert_eq!(sealed.open(&closed).unwrap(), b"a picture");
        assert_ne!(other.open(&closed).as_deref(), Some(&b"a picture"[..]));
        assert_eq!(sealed.open(&closed[..20]), None);
        assert_eq!(sealed.open(&[]), None);
    }

    #[test]
    fn what_cannot_be_read_is_refused() {
        for (key, value) in [
            ("pw", json!("")),
            ("salt", json!("xyz")),
            ("iterations", json!(0)),
            ("iterations", json!(4_000_000_000_u32)),
            ("url", json!("http://pictures.example.com/monitor.jpg.enc")),
            ("url", json!("https://user:word@pictures.example.com/a.enc")),
            ("url", json!("/monitor.jpg.enc")),
        ] {
            let mut answer = answer();
            answer[key] = value;
            assert!(Sealed::read(&answer, "pass").is_err(), "{key}");
        }
    }
}
