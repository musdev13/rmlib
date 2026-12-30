//! AES-256-GCM: a 12-byte nonce, then the ciphertext with its tag.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit};

pub(crate) fn decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, ciphertext) = data.split_at_checked(12)?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(&nonce.into(), ciphertext)
        .ok()
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn encrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Generate, Nonce};

    let nonce = Nonce::<Aes256Gcm>::generate();
    let ciphertext = Aes256Gcm::new_from_slice(key)
        .ok()?
        .encrypt(&nonce, data)
        .ok()?;
    Some([nonce.as_slice(), &ciphertext].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_wrong_key() {
        let data = encrypt(&[1; 32], b"value").unwrap();
        assert_eq!(decrypt(&[1; 32], &data).unwrap(), b"value");
        assert!(decrypt(&[2; 32], &data).is_none());
        assert!(decrypt(&[1; 32], b"short").is_none());
        assert_ne!(encrypt(&[1; 32], b"value").unwrap(), data);
        assert!(encrypt(b"not a key", b"value").is_none());
    }
}
