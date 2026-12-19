//! Provider credentials are encrypted at rest with the engine's AES-256-GCM sealer (`portal_engine::seal`). The
//! associated data binds a ciphertext to its organization and connection, so a copied secret does not decrypt
//! anywhere else.

use hmac::{Hmac, KeyInit, Mac};
use portal_engine::seal::Sealer;
use serde_json::{Map, Value};
use sha2::Sha256;

pub use portal_engine::seal::token;

#[derive(Clone)]
pub struct Vault(Sealer, Vec<u8>);

fn mac(key: &[u8], place: &str, data: &[u8]) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    m.update(place.as_bytes());
    m.update(&[0]);
    m.update(data);
    m
}

impl Vault {
    /// `INTEGRATIONS_KEY`: 32 random bytes, base64.
    pub fn from_base64(key: &str) -> Result<Self, String> {
        let sealer = Sealer::from_base64(key, "INTEGRATIONS_KEY")?;
        // A key of its own for what is only compared, never opened.
        let own = mac(key.trim().as_bytes(), "vault", b"compare");
        Ok(Self(sealer, own.finalize().into_bytes().to_vec()))
    }

    /// What is kept of a text that is only ever compared: an HMAC bound to its place.
    pub fn mac(&self, place: &str, data: &[u8]) -> Vec<u8> {
        mac(&self.1, place, data).finalize().into_bytes().to_vec()
    }

    /// Is it the text [`Vault::mac`] was given? Compared in constant time.
    pub fn mac_is(&self, place: &str, data: &[u8], kept: &[u8]) -> bool {
        mac(&self.1, place, data).verify_slice(kept).is_ok()
    }

    pub fn seal(&self, secrets: &Map<String, Value>, aad: &str) -> Result<Vec<u8>, String> {
        self.0
            .seal(secrets, aad)
            .map_err(|_| "could not encrypt the credentials".into())
    }

    pub fn open(&self, sealed: &[u8], aad: &str) -> Result<Map<String, Value>, String> {
        self.0.open(sealed, aad).map_err(|_| {
            "stored credentials cannot be decrypted (wrong key, moved or damaged data)".into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;

    fn vault() -> Vault {
        Vault::from_base64(&STANDARD.encode([7_u8; 32])).unwrap()
    }

    #[test]
    fn round_trip_and_binding() {
        let v = vault();
        let s = json!({ "auth_token": "abc" }).as_object().unwrap().clone();
        let sealed = v.seal(&s, "acme|c1|twilio").unwrap();
        assert_eq!(v.open(&sealed, "acme|c1|twilio").unwrap(), s);
        assert!(v.open(&sealed, "globex|c1|twilio").is_err());
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(v.open(&bad, "acme|c1|twilio").is_err());
        assert_ne!(v.seal(&s, "x").unwrap(), v.seal(&s, "x").unwrap());
    }

    #[test]
    fn a_kept_mac_is_bound_to_its_place_and_key() {
        let v = vault();
        let kept = v.mac("code|1", b"482913");
        assert!(v.mac_is("code|1", b"482913", &kept));
        assert!(!v.mac_is("code|1", b"482914", &kept));
        assert!(!v.mac_is("code|2", b"482913", &kept));
        assert!(!v.mac_is("code|1", b"482913", &kept[1..]));
        let other = Vault::from_base64(&STANDARD.encode([8_u8; 32])).unwrap();
        assert!(!other.mac_is("code|1", b"482913", &kept));
    }

    #[test]
    fn key_must_be_32_bytes() {
        assert!(Vault::from_base64(&STANDARD.encode([1_u8; 16])).is_err());
        assert!(Vault::from_base64("not base64!").is_err());
        assert_eq!(token(32).len(), 43);
    }
}
