//! The signature of a generic webhook: HMAC-SHA256 over the timestamp and
//! the exact body, so that the receiver knows who sent it, that nothing was
//! changed and that it is not an old message sent again.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub const EVENT: &str = "X-Lisek-Event";
pub const DELIVERY: &str = "X-Lisek-Delivery";
pub const TIMESTAMP: &str = "X-Lisek-Timestamp";
pub const SIGNATURE: &str = "X-Lisek-Signature";

/// How old a message a receiver should still accept (seconds).
pub const TOLERANCE: i64 = 300;

fn mac(key: &str, timestamp: i64, body: &[u8]) -> Hmac<Sha256> {
    // HMAC takes a key of any length.
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_bytes()).expect("HMAC accepts every key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    mac
}

/// `sha256=<hex>` of `<timestamp>.<body>`.
pub fn sign(key: &str, timestamp: i64, body: &[u8]) -> String {
    let bytes = mac(key, timestamp, body).finalize().into_bytes();
    format!("sha256={}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// What a receiver does: the signature fits (compared in constant time) and
/// the message is fresh. The documentation shows the same in Python and Node.
pub fn verify(key: &str, timestamp: &str, body: &[u8], signature: &str, now: i64) -> bool {
    let Ok(at) = timestamp.parse::<i64>() else { return false };
    let Some(hex) = signature.strip_prefix("sha256=").filter(|h| h.len() == 64 && h.is_ascii()) else { return false };
    let bytes: Option<Vec<u8>> = (0..32).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
    (now - at).abs() <= TOLERANCE && bytes.is_some_and(|b| mac(key, at, body).verify_slice(&b).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_signature() {
        // python3 -c 'import hmac,hashlib;print(hmac.new(b"tajny",b"1766600000."+b"{\"a\":1}",hashlib.sha256).hexdigest())'
        assert_eq!(sign("tajny", 1_766_600_000, b"{\"a\":1}"), "sha256=28a4b4d02128fdf4f27fa1be24fe0c9e991bbeddcc0c118ba9abe070237066fb");
    }

    #[test]
    fn only_the_right_key_body_and_time_pass() {
        let (now, body) = (1_766_600_000, b"tresc");
        let good = sign("klucz", now, body);
        let at = now.to_string();
        assert!(verify("klucz", &at, body, &good, now + 299));
        assert!(!verify("inny", &at, body, &good, now), "another key");
        assert!(!verify("klucz", &at, b"trescx", &good, now), "another body");
        assert!(!verify("klucz", &at, body, &good, now + 301), "too old");
        assert!(!verify("klucz", &(now + 1).to_string(), body, &good, now), "the time is signed too");
        for broken in ["", "sha256=", "sha256=zz", "md5=00", &good[..70], &format!("sha256={}", "ż".repeat(32))] {
            assert!(!verify("klucz", &at, body, broken, now), "{broken}");
        }
        assert!(!verify("klucz", "teraz", body, &good, now));
    }
}
