//! The two keys of this core: the one it answers for itself with, and the one push services know it by.
//!
//! They are in a file of their own, so that a copy of the journal opens nothing.

use crate::{error::log, server::write_private};
use anyhow::{Context, Result};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

/// What comes before the 32 bytes of an Ed25519 key in the usual format of public keys.
const SPKI: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];

pub struct Keys {
    own: Ed25519KeyPair,
    /// The public half of its own, as a device reads it.
    pub public: String,
    /// The name of this core everywhere: the SHA-256 of `public`.
    pub id: String,
    pub push: EcdsaKeyPair,
}

/// Both, in PKCS#8 and base64.
#[derive(Serialize, Deserialize)]
struct Kept {
    own: String,
    push: String,
}

impl Keys {
    /// They are made once: with others, every device would have to be let in again. The core of the folder `before` had
    /// one already, and this one goes on under its name.
    pub fn load(dir: &Path, before: Option<&Path>) -> Result<Self> {
        let (path, random) = (dir.join("keys.json"), SystemRandom::new());
        let mut kept = match fs::read(&path) {
            Ok(text) => serde_json::from_slice::<Kept>(&text).with_context(|| format!("{}", path.display()))?,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let kept = Kept {
                    own: BASE64.encode(Ed25519KeyPair::generate_pkcs8(&random)?),
                    push: BASE64.encode(EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random)?),
                };
                write_private(&path, &serde_json::to_vec(&kept)?)?;
                kept
            }
            Err(error) => return Err(error).with_context(|| format!("could not read {}", path.display())),
        };
        if let Some(own) = before.and_then(former).filter(|own| *own != kept.own) {
            kept.own = own;
            write_private(&path, &serde_json::to_vec(&kept)?)?;
        }
        let own = pair(&kept.own)?;
        let push = &BASE64.decode(kept.push)?;
        let push = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, push, &random)?;
        let public = BASE64.encode([&SPKI, own.public_key().as_ref()].concat());
        let public = format!("-----BEGIN PUBLIC KEY-----\n{public}\n-----END PUBLIC KEY-----\n");
        Ok(Self { own, id: crate::token::hash(&public), public, push })
    }

    pub fn sign(&self, text: &str) -> String {
        BASE64.encode(self.own.sign(text.as_bytes()))
    }
}

/// The key of the core before this one comes without its public half.
fn pair(own: &str) -> Result<Ed25519KeyPair> {
    Ok(Ed25519KeyPair::from_pkcs8_maybe_unchecked(&BASE64.decode(own)?)?)
}

/// The own key of the Boite that this one takes over from, in the same format: its file has it between two lines.
fn former(folder: &Path) -> Option<String> {
    let file = folder.join("coordination-key.pem");
    let read = || -> Result<String> {
        let own = fs::read_to_string(&file)?.lines().filter(|line| !line.starts_with('-')).collect::<String>();
        pair(&own).map(|_| own)
    };
    let own = file.exists().then(read)?;
    own.inspect_err(|error| log!("import: the key of this machine stays there: {error}")).ok()
}

/// Whether a device signed this with the key whose public half it gave.
pub fn signed(public: &str, text: &str, signature: &str) -> bool {
    let (Ok(public), Ok(signature)) = (BASE64_URL.decode(public), BASE64_URL.decode(signature)) else { return false };
    UnparsedPublicKey::new(&ED25519, public).verify(text.as_bytes(), &signature).is_ok()
}
