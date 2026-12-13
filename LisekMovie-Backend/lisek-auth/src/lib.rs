//! Login, tokens, API keys, permissions.
//!
//! Faza 2 added password hashing for the First-Run Wizard. Faza 3 adds
//! opaque session tokens for the `Authorization: LisekMovie Token=...`
//! header scheme (the project's chosen auth transport, portable across a
//! browser, a future mobile/TV app, or a headless API client) — generation
//! here, storage/lookup in `lisek-db`, and the actual HTTP extractor in
//! `lisek-server`, which is the only crate that knows about Axum.

pub mod secrets;

use std::time::Duration;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// A human-facing minimum password rule, deliberately simple — see the
/// architecture plan's rule against exposing regex-shaped requirements to
/// end users. The frontend enforces the same number so the requirement is
/// shown live, before the user ever submits the form.
pub const MIN_PASSWORD_LENGTH: usize = 8;

#[derive(Debug, Error)]
pub enum PasswordError {
    #[error("password is too long")]
    TooLong,
    #[error("password must be at least {MIN_PASSWORD_LENGTH} characters long")]
    TooShort,
    #[error("failed to hash password")]
    HashingFailed,
    #[error("stored password hash is invalid")]
    InvalidHash,
}

/// Hashes a plaintext password with Argon2id and a fresh random salt.
/// Returns the encoded hash (salt + parameters included) ready to store in
/// `users.password_hash`. The salt is generated internally, from the OS's
/// secure RNG, by `hash_password` itself — no salt handling on our side.
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    if password.len() > 1024 { return Err(PasswordError::TooLong); }
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(PasswordError::TooShort);
    }

    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash: PasswordHash| hash.to_string())
        .map_err(|_| PasswordError::HashingFailed)
}

/// Verifies a plaintext password against a previously stored hash.
/// Returns `Ok(true)`/`Ok(false)` for a well-formed hash; `Err` only if the
/// stored hash itself is corrupt (a data problem, not a wrong-password one).
pub fn verify_password(password: &str, stored_hash: &str) -> Result<bool, PasswordError> {
    match Argon2::default().verify_password(password.as_bytes(), stored_hash) {
        Ok(()) => Ok(true),
        Err(password_hash::Error::PasswordInvalid) => Ok(false),
        Err(_) => Err(PasswordError::InvalidHash),
    }
}

/// How long a session stays valid after login, with no sliding renewal —
/// a fixed 30-day expiry is simple, safe enough for a self-hosted home
/// server, and avoids the extra moving parts of short-lived-access +
/// refresh-token rotation, which mainly earns its complexity in multi-service
/// OAuth ecosystems, not a single first-party web/API client. Logging back
/// in after expiry is a one-step, low-friction action here.
pub const SESSION_TTL: Duration = Duration::from_secs(60 * 60 * 24 * 30);

/// Number of random bytes in a session token before encoding — 256 bits,
/// comfortably unguessable.
const SESSION_TOKEN_BYTES: usize = 32;

/// Generates a fresh, unguessable opaque session token (URL-safe base64,
/// unpadded — safe to put in a cookie or an `Authorization` header value
/// with no further escaping). This is the value handed to the client; only
/// [`hash_session_token`]'s output of it is ever stored.
pub fn generate_session_token() -> String {
    let mut bytes = [0u8; SESSION_TOKEN_BYTES];
    rand::fill(&mut bytes[..]);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Hashes a session token for storage/lookup — SHA-256 is fine here (unlike
/// password hashing, this isn't defending against offline brute-forcing of a
/// human-chosen secret: the input is already a full 256 bits of randomness,
/// so a fast hash loses nothing and keeps session lookups cheap). Never
/// store or log the raw token itself once this has been computed.
pub fn hash_session_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// 144 random bits, represented as a copyable 24-character temporary password.
pub fn generate_temporary_password() -> String {
    let mut bytes=[0u8;18];
    rand::fill(&mut bytes[..]);
    URL_SAFE_NO_PAD.encode(bytes)
}

// --- Faza 37 ------------------------------------------------------------------

/// Life of an access token of a session that refreshes.
pub const ACCESS_TTL: Duration = Duration::from_secs(60 * 60);
/// A refresh token expires after this long unused (each refresh moves it).
pub const REFRESH_TTL: Duration = Duration::from_secs(60 * 60 * 24 * 60);
/// Life of a media token (images, audio, book files in a URL).
pub const MEDIA_TOKEN_TTL: Duration = Duration::from_secs(15 * 60);
/// Life of a device code (sign-in on a TV).
pub const DEVICE_CODE_TTL: Duration = Duration::from_secs(10 * 60);

/// Letters of a device user code: no 0/O, 1/I/L, 2/Z, 5/S, 8/B, U/V lookalikes.
pub const USER_CODE_ALPHABET: &[u8] = b"ACDEFGHJKMNPQRTWXY34679";
/// 8 letters: 23^8 ≈ 7.8·10^10 codes (36 bits), of which a handful are live
/// at a time and guesses are limited per address and account.
pub const USER_CODE_LENGTH: usize = 8;

/// A fresh user code, `ABCD-EFGH` (stored without the dash).
pub fn generate_user_code() -> String {
    let mut out = String::with_capacity(USER_CODE_LENGTH);
    while out.len() < USER_CODE_LENGTH {
        let mut byte = [0u8; 1];
        rand::fill(&mut byte[..]);
        // Rejection sampling keeps every letter equally likely.
        let limit = 256 - 256 % USER_CODE_ALPHABET.len();
        if (byte[0] as usize) < limit {
            out.push(USER_CODE_ALPHABET[byte[0] as usize % USER_CODE_ALPHABET.len()] as char);
        }
    }
    out
}

/// What a person typed as a user code: upper case, without spaces and
/// dashes, look-alikes mapped (`0`→`O` is not in the alphabet, so it
/// simply fails). `None` when it cannot be a code.
pub fn normalize_user_code(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect();
    (code.len() == USER_CODE_LENGTH && code.bytes().all(|b| USER_CODE_ALPHABET.contains(&b))).then_some(code)
}

/// `ABCDEFGH` → `ABCD-EFGH`.
pub fn format_user_code(code: &str) -> String {
    if code.len() == USER_CODE_LENGTH {
        format!("{}-{}", &code[..4], &code[4..])
    } else {
        code.to_owned()
    }
}

/// Prefix of a media token, so it is never mistaken for a session token.
pub const MEDIA_TOKEN_PREFIX: &str = "m1.";

type HmacSha256 = hmac::Hmac<Sha256>;

/// A media token: the session it belongs to and when it expires, signed
/// with the server's key. It only opens images and media files, and stops
/// working when the session ends.
pub fn media_token(key: &[u8], session_id: [u8; 16], expires_unix: i64) -> String {
    use hmac::{KeyInit, Mac};
    let mut payload = Vec::with_capacity(24);
    payload.extend_from_slice(&session_id);
    payload.extend_from_slice(&expires_unix.to_be_bytes());
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(&payload);
    payload.extend_from_slice(&mac.finalize().into_bytes());
    format!("{MEDIA_TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(payload))
}

/// The session id of a valid, unexpired media token.
pub fn verify_media_token(key: &[u8], token: &str, now_unix: i64) -> Option<[u8; 16]> {
    use hmac::{KeyInit, Mac};
    let bytes = URL_SAFE_NO_PAD.decode(token.strip_prefix(MEDIA_TOKEN_PREFIX)?).ok()?;
    if bytes.len() != 56 {
        return None;
    }
    let (payload, tag) = bytes.split_at(24);
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).ok()?;
    mac.update(payload);
    mac.verify_slice(tag).ok()?;
    let expires = i64::from_be_bytes(payload[16..24].try_into().ok()?);
    if expires < now_unix {
        return None;
    }
    payload[..16].try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_scaffold_compiles() {
        assert_eq!(env!("CARGO_PKG_NAME"), "lisek-auth");
    }

    #[test]
    fn session_tokens_are_unique_and_url_safe() {
        let a = generate_session_token();
        let b = generate_session_token();
        assert_ne!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[test]
    fn hashing_a_token_is_deterministic_but_one_way() {
        let token = generate_session_token();
        let hash_a = hash_session_token(&token);
        let hash_b = hash_session_token(&token);
        assert_eq!(hash_a, hash_b, "same token must hash the same way");
        assert_ne!(hash_a, token, "the hash must not just echo the token back");
    }

    #[test]
    fn hash_and_verify_round_trip() {
        let hash = hash_password("correct-horse-battery").unwrap();
        assert!(verify_password("correct-horse-battery", &hash).unwrap());
        assert!(!verify_password("wrong-password", &hash).unwrap());
    }

    #[test]
    fn rejects_passwords_shorter_than_the_minimum() {
        assert!(matches!(
            hash_password("short"),
            Err(PasswordError::TooShort)
        ));
    }

    #[test]
    fn two_hashes_of_the_same_password_differ() {
        // Different random salts each time — proves we're not doing anything
        // silly like a fixed/no salt.
        let a = hash_password("correct-horse-battery").unwrap();
        let b = hash_password("correct-horse-battery").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn user_codes_use_the_alphabet_and_normalise() {
        for _ in 0..200 {
            let code = generate_user_code();
            assert_eq!(code.len(), USER_CODE_LENGTH);
            assert!(code.bytes().all(|b| USER_CODE_ALPHABET.contains(&b)));
            let typed = format_user_code(&code).to_lowercase();
            assert_eq!(normalize_user_code(&typed).as_deref(), Some(code.as_str()));
        }
        assert_eq!(normalize_user_code("abcd efgh"), None, "B is not in the alphabet");
        assert_eq!(normalize_user_code("ACDE-FGH"), None);
        assert_eq!(normalize_user_code("acde fghj").as_deref(), Some("ACDEFGHJ"));
    }

    #[test]
    fn media_tokens_are_signed_and_expire() {
        let key = b"server-key";
        let id = [7u8; 16];
        let token = media_token(key, id, 1_000);
        assert!(token.starts_with(MEDIA_TOKEN_PREFIX));
        assert_eq!(verify_media_token(key, &token, 999), Some(id));
        assert_eq!(verify_media_token(key, &token, 1_001), None, "expired");
        assert_eq!(verify_media_token(b"other", &token, 999), None, "another key");
        let mut forged = token.clone();
        forged.pop();
        forged.push(if token.ends_with('A') { 'B' } else { 'A' });
        assert_eq!(verify_media_token(key, &forged, 999), None, "tampered");
        assert_eq!(verify_media_token(key, "not-a-token", 0), None);
    }
}
