//! The keys of this core: the one it answers for itself with, the one other machines of its [group](crate::group) seal
//! for, and the one push services know it by.
//!
//! They are in a file of their own, so that a copy of the journal opens nothing.

use crate::{group::seal, server::write_private, token};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

/// What comes before the 32 bytes of an Ed25519 key in the usual format of public keys.
const SPKI: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
const BEGIN: &str = "-----BEGIN PUBLIC KEY-----\n";
const END: &str = "\n-----END PUBLIC KEY-----\n";

pub struct Keys {
    own: Ed25519KeyPair,
    /// The public half of its own, as a device reads it.
    pub public: String,
    /// The name of this core everywhere: the SHA-256 of `public`.
    pub id: String,
    pub sealed: [u8; 32],
    pub sealed_public: String,
    pub push: EcdsaKeyPair,
}

/// All of them in base64, and in PKCS#8 but for `sealed`, which is its 32 bytes.
#[derive(Serialize, Deserialize)]
struct Kept {
    own: String,
    #[serde(default)]
    sealed: String,
    push: String,
}

impl Keys {
    /// They are made once: with others, every device would have to be let in again. With the folder of the core `before`
    /// this one goes on under the name of that, unless somebody already knows it by its own.
    pub fn load(dir: &Path, before: Option<&Path>, is_known: bool) -> Result<Self> {
        let (path, random) = (dir.join("keys.json"), SystemRandom::new());
        let mut kept = match fs::read(&path) {
            Ok(text) => serde_json::from_slice::<Kept>(&text).with_context(|| format!("{}", path.display()))?,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let kept = Kept {
                    own: BASE64.encode(Ed25519KeyPair::generate_pkcs8(&random)?),
                    sealed: String::new(),
                    push: BASE64.encode(EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random)?),
                };
                write_private(&path, &serde_json::to_vec(&kept)?)?;
                kept
            }
            Err(error) => return Err(error).with_context(|| format!("could not read {}", path.display())),
        };
        let last = (kept.own.clone(), kept.sealed.clone());
        if let Some((own, sealed)) = before.map(former).transpose()? {
            if own != kept.own && is_known {
                bail!("devices or a group know this core by a name of its own, so it cannot take that of another one");
            }
            (kept.own, kept.sealed) = (own, sealed.unwrap_or(kept.sealed));
        }
        if kept.sealed.is_empty() {
            kept.sealed = BASE64.encode(seal::random().map_err(crate::error::Error::into_anyhow)?);
        }
        if (&kept.own, &kept.sealed) != (&last.0, &last.1) {
            write_private(&path, &serde_json::to_vec(&kept)?)?;
        }
        let own = pair(&kept.own)?;
        let push = &BASE64.decode(kept.push)?;
        let push = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, push, &random)?;
        let public = format!("{BEGIN}{}{END}", BASE64.encode([&SPKI, own.public_key().as_ref()].concat()));
        let sealed = BASE64.decode(&kept.sealed)?.try_into().map_err(|_| anyhow!("{}: a torn key", path.display()))?;
        let sealed_public = seal::public(&sealed);
        Ok(Self { own, id: token::hash(&public), public, sealed, sealed_public, push })
    }

    pub fn sign(&self, text: &str) -> String {
        BASE64.encode(self.own.sign(text.as_bytes()))
    }
}

/// The key of the core before this one comes without its public half.
fn pair(own: &str) -> Result<Ed25519KeyPair> {
    Ok(Ed25519KeyPair::from_pkcs8_maybe_unchecked(&BASE64.decode(own)?)?)
}

/// The own key of the Boite that this one takes over from, and the one machines sealed for if it was in a group. Its
/// files have them between two lines.
fn former(folder: &Path) -> Result<(String, Option<String>)> {
    let read = |name: &str| -> Result<String> {
        let text = fs::read_to_string(folder.join(name))?;
        Ok(text.lines().filter(|line| !line.starts_with('-')).collect())
    };
    let own = read("coordination-key.pem").and_then(|own| pair(&own).map(|_| own));
    let own = own.with_context(|| format!("the machine of {} has no key to take", folder.display()))?;
    // Its last 32 bytes, after what says which kind it is.
    let sealed = read("group-box-key.pem").and_then(|key| Ok(BASE64.decode(key)?));
    Ok((own, sealed.ok().and_then(|key| key.last_chunk::<32>().map(|key| BASE64.encode(key)))))
}

/// Whether a device signed this with the key whose public half it gave.
pub fn signed(public: &str, text: &str, signature: &str) -> bool {
    let (Ok(public), Ok(signature)) = (BASE64_URL.decode(public), BASE64_URL.decode(signature)) else { return false };
    UnparsedPublicKey::new(&ED25519, public).verify(text.as_bytes(), &signature).is_ok()
}

/// What a device with this public key is called.
pub fn device_name(public: &str) -> Option<String> {
    BASE64_URL.decode(public).ok().filter(|key| key.len() == 32).map(token::hash)
}

/// The 32 bytes of the key of a machine, from the one way it is written.
fn half(public: &str) -> Option<Vec<u8>> {
    let whole = BASE64.decode(public.strip_prefix(BEGIN)?.strip_suffix(END)?).ok()?;
    whole.strip_prefix(&SPKI).filter(|half| half.len() == 32).map(<[u8]>::to_vec)
}

/// What a machine with this public key is called.
pub fn name_of(public: &str) -> Option<String> {
    half(public).map(|_| token::hash(public))
}

/// Whether the machine with this public key signed this.
pub fn vouched(public: &str, text: &str, signature: &str) -> bool {
    let (Some(public), Ok(signature)) = (half(public), BASE64.decode(signature)) else { return false };
    UnparsedPublicKey::new(&ED25519, public).verify(text.as_bytes(), &signature).is_ok()
}
