//! What makes a notification a secret between this core and one browser, and what says who sends it: RFC 8291 and 8292.
//! The push service in between learns when, how much and for whom.

use crate::error::Result;
use api::{Time, push::Keys};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    error::Unspecified,
    hkdf::{HKDF_SHA256, KeyType, Salt},
    rand::{SecureRandom, SystemRandom},
    signature::{EcdsaKeyPair, KeyPair},
};
use serde_json::json;
use std::time::Duration;

/// Push services refuse a day or more.
const VALID: Duration = Duration::from_secs(12 * 60 * 60);

/// `text` as only the browser with these keys reads it. Fails on keys that are none.
pub fn seal(keys: &Keys, text: &[u8]) -> Result<Vec<u8>> {
    let (theirs, auth) = (BASE64.decode(&keys.p256dh)?, BASE64.decode(&keys.auth)?);
    let random = SystemRandom::new();
    let mut salt = [0; 16];
    random.fill(&mut salt)?;
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &random)?;
    let public = own.compute_public_key()?;
    let theirs = UnparsedPublicKey::new(&ECDH_P256, theirs);
    Ok(agree_ephemeral(own, &theirs, |shared| close(shared, theirs.bytes(), &auth, public.as_ref(), salt, text))??)
}

/// The number of bytes to derive.
struct Bytes(usize);

impl KeyType for Bytes {
    fn len(&self) -> usize {
        self.0
    }
}

fn close(
    shared: &[u8],
    theirs: &[u8],
    auth: &[u8],
    own: &[u8],
    salt: [u8; 16],
    text: &[u8],
) -> Result<Vec<u8>, Unspecified> {
    let mut secret = [0; 32];
    let both = [b"WebPush: info\0", theirs, own];
    Salt::new(HKDF_SHA256, auth).extract(shared).expand(&both, Bytes(32))?.fill(&mut secret)?;
    let secret = Salt::new(HKDF_SHA256, &salt).extract(&secret);
    let key = UnboundKey::from(secret.expand(&[b"Content-Encoding: aes128gcm\0"], &AES_128_GCM)?);
    let mut nonce = [0; 12];
    secret.expand(&[b"Content-Encoding: nonce\0"], Bytes(12))?.fill(&mut nonce)?;
    // One record, the last: 2 ends it.
    let mut sealed = [text, &[2]].concat();
    let nonce = Nonce::assume_unique_for_key(nonce);
    LessSafeKey::new(key).seal_in_place_append_tag(nonce, Aad::empty(), &mut sealed)?;
    Ok([&salt[..], &4096_u32.to_be_bytes(), &[own.len() as u8], own, &sealed].concat())
}

/// Says to the push service at `origin` that this core sends, and where its owner is found.
pub fn sign(key: &EcdsaKeyPair, origin: &str, subject: &str) -> Result<String> {
    let claims = json!({ "aud": origin, "exp": (Time::now() + VALID).0 / 1000, "sub": subject });
    let claims =
        [r#"{"typ":"JWT","alg":"ES256"}"#.into(), claims.to_string()].map(|part| BASE64.encode(part)).join(".");
    let signature = BASE64.encode(key.sign(&SystemRandom::new(), claims.as_bytes())?);
    Ok(format!("vapid t={claims}.{signature}, k={}", BASE64.encode(key.public_key())))
}

#[cfg(test)]
mod tests {
    use super::{BASE64, Engine, close};

    /// The example of RFC 8291.
    #[test]
    fn a_notification_is_sealed_as_every_browser_opens_it() {
        let [shared, theirs, auth, own, salt] = [
            "kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs",
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            "BTBZMqHH6r4Tts7J_aSIgg",
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
            "DGv6ra1nlYgDCS1FRnbzlw",
        ]
        .map(|text| BASE64.decode(text).unwrap());
        let text = b"When I grow up, I want to be a watermelon";
        let sealed = close(&shared, &theirs, &auth, &own, salt.try_into().unwrap(), text).unwrap();
        assert_eq!(
            BASE64.encode(sealed),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK\
             6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }
}
