use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use pasting_domain::ports::CryptoEnvelope;
use pasting_domain::{DomainError, DomainResult};
use rand::RngCore;
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Domain-separated keys derived from a user's master passphrase via Argon2id + HKDF-SHA256.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct DerivedKeyBundle {
    pub payload_key: [u8; 32],
    pub blob_key: [u8; 32],
    pub dedup_index_key: [u8; 32],
}

impl DerivedKeyBundle {
    /// Derives a deterministic key bundle from `passphrase` and a 16+ byte user `salt`.
    pub fn from_passphrase(passphrase: &[u8], salt: &[u8]) -> DomainResult<Self> {
        if salt.len() < 16 {
            return Err(DomainError::Crypto(
                "Argon2id salt must be at least 16 bytes".into(),
            ));
        }

        let mut master = [0u8; 32];
        Argon2::default()
            .hash_password_into(passphrase, salt, &mut master)
            .map_err(|err| DomainError::Crypto(format!("Argon2id derivation failed: {err}")))?;

        let hk = Hkdf::<Sha256>::new(Some(salt), &master);
        master.zeroize();

        let mut payload_key = [0u8; 32];
        let mut blob_key = [0u8; 32];
        let mut dedup_index_key = [0u8; 32];

        hk.expand(b"pasting/v1/payload-xchacha20", &mut payload_key)
            .map_err(|err| DomainError::Crypto(format!("HKDF payload_key failed: {err}")))?;
        hk.expand(b"pasting/v1/blob-xchacha20", &mut blob_key)
            .map_err(|err| DomainError::Crypto(format!("HKDF blob_key failed: {err}")))?;
        hk.expand(b"pasting/v1/dedup-index", &mut dedup_index_key)
            .map_err(|err| DomainError::Crypto(format!("HKDF dedup_index_key failed: {err}")))?;

        Ok(Self {
            payload_key,
            blob_key,
            dedup_index_key,
        })
    }
}

/// Client-side E2EE adapter using AEAD `XChaCha20-Poly1305` (24-byte random nonce + AAD).
#[derive(ZeroizeOnDrop)]
pub struct XChaCha20Crypto {
    #[zeroize(skip)]
    key_id: String,
    key: [u8; 32],
}

impl XChaCha20Crypto {
    pub fn new(key_id: impl Into<String>, key: [u8; 32]) -> Self {
        Self {
            key_id: key_id.into(),
            key,
        }
    }
}

impl CryptoEnvelope for XChaCha20Crypto {
    fn key_id(&self) -> &str {
        &self.key_id
    }

    fn encrypt(&self, plaintext: &[u8], aad: &[u8]) -> DomainResult<([u8; 24], Vec<u8>)> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let mut nonce_bytes = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);

        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|err| DomainError::Crypto(format!("XChaCha20 encrypt failed: {err}")))?;

        Ok((nonce_bytes, ciphertext))
    }

    fn decrypt(&self, nonce: &[u8; 24], ciphertext: &[u8], aad: &[u8]) -> DomainResult<Vec<u8>> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| DomainError::Crypto("XChaCha20 authentication failed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_e2ee_and_rejects_aad_tampering() {
        let salt = b"0123456789abcdef_pasting_salt";
        let bundle = DerivedKeyBundle::from_passphrase(b"correct-horse-battery", salt).unwrap();
        let crypto = XChaCha20Crypto::new("key-v1", bundle.payload_key);

        let aad = b"pasting:v1:user-42:item-99";
        let secret = b"pub async fn sync_deltas() {}";

        let (nonce, ciphertext) = crypto.encrypt(secret, aad).unwrap();
        assert_ne!(ciphertext, secret);

        let decrypted = crypto.decrypt(&nonce, &ciphertext, aad).unwrap();
        assert_eq!(decrypted, secret);

        // Wrong AAD must fail authentication
        assert!(
            crypto
                .decrypt(&nonce, &ciphertext, b"pasting:v1:user-42:item-OTHER")
                .is_err()
        );

        // Wrong key must fail authentication
        let other_bundle = DerivedKeyBundle::from_passphrase(b"different-passphrase", salt).unwrap();
        let other_crypto = XChaCha20Crypto::new("key-v1", other_bundle.payload_key);
        assert!(other_crypto.decrypt(&nonce, &ciphertext, aad).is_err());

        // Short salt rejected
        assert!(DerivedKeyBundle::from_passphrase(b"pass", b"short").is_err());
    }
}
