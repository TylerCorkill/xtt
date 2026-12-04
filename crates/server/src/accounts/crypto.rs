//! Authenticated encryption with `XTT_SECRET_KEY` (AES-256-GCM).
//!
//! Each use derives its own subkey (`sha256(purpose || key)`), so the OAuth state cookie
//! and, later, TOTP secrets never share a key. Sealed values are
//! `base64url(nonce || ciphertext+tag)`; `aad` binds a value to where it's used (e.g. the
//! cookie name), so one can't be replayed in another slot.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

const NONCE_LEN: usize = 12;

pub struct Sealer(Aes256Gcm);

impl Sealer {
    pub fn new(secret_key: &[u8; 32], purpose: &str) -> Self {
        let mut h = Sha256::new();
        h.update(purpose.as_bytes());
        h.update([0]);
        h.update(secret_key);
        let subkey: [u8; 32] = h.finalize().into();
        Self(Aes256Gcm::new_from_slice(&subkey).expect("32-byte key"))
    }

    pub fn seal(&self, aad: &[u8], plaintext: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(self.seal_raw(aad, plaintext))
    }

    /// `seal` without the base64: `nonce || ciphertext+tag`, for storing in a BLOB.
    pub fn seal_raw(&self, aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).expect("OS random source unavailable");
        let ct = self
            .0
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("AES-GCM encryption cannot fail for small inputs");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        out
    }

    /// `None` if `sealed` is malformed, was tampered with, or was sealed for other `aad`.
    pub fn open(&self, aad: &[u8], sealed: &str) -> Option<Vec<u8>> {
        self.open_raw(aad, &URL_SAFE_NO_PAD.decode(sealed).ok()?)
    }

    /// `open` for a value from `seal_raw`.
    pub fn open_raw(&self, aad: &[u8], raw: &[u8]) -> Option<Vec<u8>> {
        let (nonce, ct) = raw.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_from(nonce).ok()?;
        self.0.decrypt(&nonce, Payload { msg: ct, aad }).ok()
    }
}

/// Random bytes as base64url, for `state`, nonces and the like.
pub fn random_token(len: usize) -> String {
    let mut b = vec![0u8; len];
    getrandom::fill(&mut b).expect("OS random source unavailable");
    URL_SAFE_NO_PAD.encode(b)
}

/// Equality without an early exit on the first differing byte.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tamper_detection() {
        let s = Sealer::new(&[1; 32], "test");
        let sealed = s.seal(b"cookie", b"hello");
        assert_eq!(s.open(b"cookie", &sealed).as_deref(), Some(&b"hello"[..]));
        // Wrong aad, wrong purpose, wrong key.
        assert_eq!(s.open(b"other", &sealed), None);
        assert_eq!(Sealer::new(&[1; 32], "totp").open(b"cookie", &sealed), None);
        assert_eq!(Sealer::new(&[2; 32], "test").open(b"cookie", &sealed), None);
        // Flipped bit, truncation, junk.
        let mut raw = URL_SAFE_NO_PAD.decode(&sealed).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        assert_eq!(s.open(b"cookie", &URL_SAFE_NO_PAD.encode(raw)), None);
        assert_eq!(s.open(b"cookie", &sealed[..10]), None);
        assert_eq!(s.open(b"cookie", "!!"), None);
        // Fresh nonce each time.
        assert_ne!(s.seal(b"cookie", b"hello"), sealed);
    }

    #[test]
    fn short_and_truncated_inputs_are_rejected() {
        let s = Sealer::new(&[1; 32], "test");
        let raw = s.seal_raw(b"cookie", b"hello");
        assert_eq!(s.open_raw(b"cookie", &raw).as_deref(), Some(&b"hello"[..]));
        // Every truncation, including ones shorter than a nonce or with no tag left.
        for n in 0..raw.len() {
            assert_eq!(s.open_raw(b"cookie", &raw[..n]), None, "len {n}");
        }
        // Too-short inputs through the base64 path.
        assert_eq!(s.open(b"cookie", ""), None);
        assert_eq!(s.open(b"cookie", &URL_SAFE_NO_PAD.encode([0u8; NONCE_LEN - 1])), None);
        assert_eq!(s.open(b"cookie", &URL_SAFE_NO_PAD.encode([0u8; NONCE_LEN])), None);
        // A truncated sealed cookie.
        let sealed = s.seal(b"cookie", b"hello");
        for n in 0..sealed.len() {
            assert_eq!(s.open(b"cookie", &sealed[..n]), None, "len {n}");
        }
    }

    #[test]
    fn ct_eq_compares() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert_eq!(random_token(16).len(), 22);
    }
}
