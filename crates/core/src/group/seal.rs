//! What two machines say to each other: signed by the one that speaks, and readable by the other only, whatever is on the
//! way.
//!
//! Each request is sealed with a key made for it and the lasting key of the machine it goes to, and its answer with a
//! second key that both know from the first. The two names are part of both, so nothing said to one machine passes for
//! something said to another. As with [the list](super::roster), every version writes this the same way.

use crate::{
    error::Result,
    keys::{self, Keys},
};
use anyhow::{Context, anyhow, ensure};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    digest::{SHA256, digest},
    hkdf::{HKDF_SHA256, Salt},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

const LABEL: &str = "boite-group-seal-v1";
/// The header of every message and what it says when the message is sealed: no machine of a group says it otherwise.
pub const SIGNATURE: &str = "x-boite-signature";
pub const SEALED: &str = "sealed-v1";

/// Who asks whom.
#[derive(Clone, Debug)]
pub struct Way {
    pub from: String,
    pub to: String,
}

/// What the answer to a request is sealed with.
pub struct Answer {
    key: [u8; 32],
    way: Way,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    epk: String,
    iv: String,
    ct: String,
}

pub fn random() -> Result<[u8; 32]> {
    let mut made = [0; 32];
    SystemRandom::new().fill(&mut made)?;
    Ok(made)
}

/// The half that others seal for.
pub fn public(own: &[u8; 32]) -> String {
    BASE64.encode(x25519(*own, X25519_BASEPOINT_BYTES))
}

/// `secret` is something else that both know: one who only read the public key of the other cannot speak then.
pub fn seal(text: &str, theirs: &str, way: Way, secret: Option<&[u8; 32]>) -> Result<(Vec<u8>, Answer)> {
    let own = random()?;
    let (epk, their_half) = (public(&own), half(theirs)?);
    let (request, answer) = keys_of(x25519(own, their_half), &epk, theirs, &way, secret)?;
    let body = close(text, &request, epk, "request", &way)?;
    Ok((body, Answer { key: answer, way }))
}

pub fn open(body: &[u8], own: &Keys, way: Way, secret: Option<&[u8; 32]>) -> Result<(String, Answer)> {
    let envelope: Envelope = serde_json::from_slice(body)?;
    let shared = x25519(own.sealed, half(&envelope.epk)?);
    let (request, answer) = keys_of(shared, &envelope.epk, &own.sealed_public, &way, secret)?;
    Ok((reveal(&envelope, &request, "request", &way)?, Answer { key: answer, way }))
}

/// What tells one request from any other, however its JSON is spaced.
pub fn name(body: &[u8]) -> Result<String> {
    let Envelope { epk, iv, ct, .. } = serde_json::from_slice(body)?;
    Ok(crate::token::hash([BASE64.decode(epk)?, BASE64.decode(iv)?, BASE64.decode(ct)?].concat()))
}

impl Answer {
    pub fn seal(&self, text: &str) -> Result<Vec<u8>> {
        close(text, &self.key, String::new(), "response", &self.way)
    }

    pub fn open(&self, body: &[u8]) -> Result<String> {
        reveal(&serde_json::from_slice(body)?, &self.key, "response", &self.way)
    }
}

/// `body` with the signature of this machine before it. `kind` keeps what is said in one place from being repeated in
/// another.
pub fn sign(own: &Keys, kind: &str, body: &str) -> String {
    format!("{}\n{body}", own.sign(&format!("{kind}{body}")))
}

/// What was signed that way with the key whose public half is `theirs`.
pub fn read<'a>(theirs: &str, kind: &str, text: &'a str) -> Result<&'a str> {
    let (signature, body) = text.split_once('\n').context("it is not signed")?;
    ensure_or(keys::vouched(theirs, &format!("{kind}{body}"), signature), "the signature is wrong")?;
    Ok(body)
}

fn ensure_or(is_so: bool, why: &'static str) -> Result<()> {
    if is_so { Ok(()) } else { Err(anyhow!(why).into()) }
}

fn half(key: &str) -> Result<[u8; 32]> {
    BASE64.decode(key)?.try_into().map_err(|_| anyhow!("a key has 32 bytes").into())
}

fn keys_of(
    shared: [u8; 32],
    epk: &str,
    sealed_for: &str,
    Way { from, to }: &Way,
    secret: Option<&[u8; 32]>,
) -> anyhow::Result<([u8; 32], [u8; 32])> {
    // Some public keys give the same secret whoever uses them.
    ensure!(shared != [0; 32], "the key is weak");
    let info = format!("{LABEL}\n{from}\n{to}\n{epk}\n{sealed_for}");
    pair(&shared, secret, &info)
}

/// Two keys that whoever knows `secret` can make, and nobody else, and `other` too when there is one: what is said
/// `about` them makes them others.
pub fn pair(secret: &[u8], other: Option<&[u8; 32]>, about: &str) -> anyhow::Result<([u8; 32], [u8; 32])> {
    struct Both;
    impl ring::hkdf::KeyType for Both {
        fn len(&self) -> usize {
            64
        }
    }
    let made = Salt::new(HKDF_SHA256, other.unwrap_or(&[0; 32])).extract(secret);
    let mut keys = [0; 64];
    made.expand(&[about.as_bytes()], Both)?.fill(&mut keys)?;
    let (one, two) = keys.split_at(32);
    Ok((one.try_into()?, two.try_into()?))
}

fn around(what: &str, Way { from, to }: &Way) -> String {
    format!("{LABEL}\n{what}\n{from}\n{to}")
}

fn close(text: &str, key: &[u8], epk: String, what: &str, way: &Way) -> Result<Vec<u8>> {
    let mut iv = [0; NONCE_LEN];
    SystemRandom::new().fill(&mut iv)?;
    let mut ct = text.as_bytes().to_vec();
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key)?);
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::from(around(what, way)), &mut ct)?;
    Ok(serde_json::to_vec(&Envelope { v: 1, epk, iv: BASE64.encode(iv), ct: BASE64.encode(ct) })?)
}

fn reveal(envelope: &Envelope, key: &[u8], what: &str, way: &Way) -> Result<String> {
    ensure_or(envelope.v == 1, "it is sealed in another way")?;
    let iv = Nonce::try_assume_unique_for_key(&BASE64.decode(&envelope.iv)?)?;
    let mut text = BASE64.decode(&envelope.ct)?;
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key)?);
    let length = key.open_in_place(iv, Aad::from(around(what, way)), &mut text)?.len();
    text.truncate(length);
    Ok(String::from_utf8(text)?)
}

/// The SHA-256 of a text, as a secret both sides can make.
pub fn secret(text: &str) -> [u8; 32] {
    digest(&SHA256, text.as_bytes()).as_ref().try_into().expect("a digest has 32 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn only_the_two_machines_read_it() {
        let folder = env::temp_dir().join(format!("boite-seal-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let own = Keys::load(&folder, None, false).unwrap();
        fs::remove_dir_all(folder).unwrap();
        let way = |from: &str, to: &str| Way { from: from.into(), to: to.into() };
        let secret = Some(&[1; 32]);
        let (body, asked) = seal("a question", &own.sealed_public, way("a", "b"), secret).unwrap();
        let (text, answered) = open(&body, &own, way("a", "b"), secret).unwrap();
        assert_eq!(text, "a question");
        assert_eq!(asked.open(&answered.seal("an answer").unwrap()).unwrap(), "an answer");
        for (way, secret, why) in [
            (way("c", "b"), secret, "from another machine"),
            (way("a", "c"), secret, "for another machine"),
            (way("a", "b"), Some(&[2; 32]), "with another invitation"),
            (way("a", "b"), None, "without one"),
        ] {
            assert!(open(&body, &own, way, secret).is_err(), "{why}");
        }
        assert!(asked.open(&body).is_err(), "a question is no answer");
        // The same question however it is written, and another one each time it is asked.
        let spaced = String::from_utf8(body.clone()).unwrap().replace(',', " , ");
        assert_eq!(name(&body).unwrap(), name(spaced.as_bytes()).unwrap());
        let again = seal("a question", &own.sealed_public, way("a", "b"), secret).unwrap().0;
        assert_ne!(name(&body).unwrap(), name(&again).unwrap());
        let signed = sign(&own, "here\n", "said");
        assert_eq!(read(&own.public, "here\n", &signed).unwrap(), "said");
        assert!(read(&own.public, "there\n", &signed).is_err() && read(&own.public, "here\n", "said").is_err());
    }
}
