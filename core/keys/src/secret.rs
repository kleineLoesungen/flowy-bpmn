//! The text of an API key and its hash (ADR 24).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Every key starts with this, so the gateway can tell keys from other tokens.
pub const PREFIX: &str = "fk_";
/// Random bytes in a key.
const RANDOM_BYTES: usize = 32;
/// Characters after [`PREFIX`] kept for recognising a key.
const SHOWN_CHARS: usize = 8;

/// A new key: its text, shown once, and what is stored of it.
pub struct NewSecret {
    pub text: String,
    pub hash: Vec<u8>,
    pub prefix: String,
}

/// Makes a key from 32 random bytes.
///
/// # Errors
///
/// Returns the error of the operating system's random source.
pub fn generate() -> Result<NewSecret, getrandom::Error> {
    let mut bytes = [0_u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes)?;
    let text = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    Ok(NewSecret {
        hash: hash(&text),
        prefix: text[..PREFIX.len() + SHOWN_CHARS].to_owned(),
        text,
    })
}

/// SHA-256 of a key's text. A slow hash is not needed: keys are random.
#[must_use]
pub fn hash(text: &str) -> Vec<u8> {
    Sha256::digest(text.as_bytes()).to_vec()
}

/// The key in an `Authorization: Bearer fk_…` header, if it looks like one.
#[must_use]
pub fn from_authorization(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(char::is_whitespace)?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && token.starts_with(PREFIX) && token.len() < 200)
        .then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_random_and_only_their_start_is_kept() {
        let one = generate().unwrap();
        let two = generate().unwrap();
        assert_ne!(one.text, two.text);
        assert!(one.text.starts_with("fk_"));
        assert_eq!(one.text.len(), 3 + 43);
        assert_eq!(one.prefix, one.text[..11]);
        assert_eq!(one.hash, hash(&one.text));
        assert_eq!(one.hash.len(), 32);
    }

    #[test]
    fn reads_bearer_keys_only() {
        assert_eq!(from_authorization("Bearer fk_abc"), Some("fk_abc"));
        assert_eq!(from_authorization("bearer   fk_abc "), Some("fk_abc"));
        assert_eq!(from_authorization("Bearer eyJhbGci"), None);
        assert_eq!(from_authorization("Basic fk_abc"), None);
        assert_eq!(from_authorization("fk_abc"), None);
    }
}
