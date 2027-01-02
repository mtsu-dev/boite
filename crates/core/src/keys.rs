//! The keys of this core: the one it answers for itself with, the one other machines of its [group](crate::group) seal
//! for, and the one push services know it by.
//!
//! They are in a file of their own, so that a copy of the journal opens nothing.

use crate::{
    announcements,
    disk::write_private,
    error::{self, log, refuse},
    group::seal,
    token,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use api::{Time, announcements::Announcement};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// What comes before the 32 bytes of an Ed25519 key in the usual format of public keys.
const SPKI: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
/// What PKCS#8 has before the 32 bytes of a P-256 key, and between them and the 65 of its public half.
const P256: [u8; 36] = [
    0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
    0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04, 0x6d, 0x30, 0x6b, 0x02, 0x01, 0x01, 0x04, 0x20,
];
const P256_PUBLIC: [u8; 5] = [0xa1, 0x44, 0x03, 0x42, 0x00];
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
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    own: String,
    #[serde(default)]
    sealed: String,
    push: String,
}

impl Kept {
    fn make() -> Result<Self> {
        let random = SystemRandom::new();
        Ok(Self {
            own: BASE64.encode(Ed25519KeyPair::generate_pkcs8(&random)?),
            sealed: String::new(),
            push: BASE64.encode(EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random)?),
        })
    }

    /// Those of the file, if there is one and each of them makes sense.
    fn read(path: &Path) -> Result<Option<Self>> {
        let kept = match fs::read(path) {
            Ok(text) => serde_json::from_slice::<Self>(&text)?,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let sealed = if kept.sealed.is_empty() { seal_key()? } else { kept.sealed.clone() };
        Keys::of(&Self { sealed, ..kept.clone() })?;
        Ok(Some(kept))
    }
}

fn seal_key() -> Result<String> {
    Ok(BASE64.encode(seal::random().map_err(error::Error::into_anyhow)?))
}

/// The file that nobody can read, and since when this core knows.
static UNREADABLE: OnceLock<(PathBuf, Time)> = OnceLock::new();

/// Refuses what another machine, a contact or a push service would know this core by, while nobody can read its keys. Its
/// group would take it for a stranger, and it would take itself out of the group for that.
pub fn check() -> error::Result<()> {
    let Some((path, _)) = UNREADABLE.get() else { return Ok(()) };
    refuse!(
        { "says": "keys-unreadable", "file": path },
        "{} is damaged, and other devices, machines and contacts know this machine by it. Put a copy you saved in its place, or move it away to have new keys, then restart Boite. With new keys, add your devices again.",
        path.display()
    )
}

/// What a person is told for as long as that lasts.
pub fn notice() -> Option<Announcement> {
    let (path, since) = UNREADABLE.get()?;
    let en = format!(
        "Your conversations are all here, but your other devices, machines and contacts do not recognize this machine any more: {} is damaged. It was left as it is. Put a copy you saved in its place, or move it away to have new keys, then restart Boite. With new keys, add your devices again. Phones get no notification meanwhile.",
        path.display()
    );
    let fr = format!(
        "Vos conversations sont toutes là, mais vos autres appareils, vos machines et vos contacts ne reconnaissent plus cette machine : {} est endommagé. Ce fichier a été laissé tel quel. Mettez à sa place une copie que vous aviez enregistrée, ou déplacez-le pour obtenir de nouvelles clés, puis redémarrez Boite. Avec de nouvelles clés, ajoutez de nouveau vos appareils. D'ici là, les téléphones ne reçoivent aucune notification.",
        path.display()
    );
    let titles = ["The keys of this machine cannot be read", "Les clés de cette machine sont illisibles"];
    Some(announcements::local("keys-unreadable", *since, titles, [en, fr]))
}

impl Keys {
    /// They are made once: with others, every device would have to be let in again. With the keys of the core `before` this
    /// one goes on under the name of that, unless somebody already knows it by its own.
    ///
    /// Those that nobody can read stay where they are, to the byte: only a person can say that they are lost. The core
    /// has others until it ends, and [does nothing with them](check) that somebody else would know it by.
    pub fn load(dir: &Path, before: Option<Former>, is_known: bool) -> Result<Self> {
        let path = dir.join("keys.json");
        let mut kept = match Kept::read(&path) {
            Ok(Some(kept)) => kept,
            Ok(None) => {
                let kept = Kept::make()?;
                write_private(&path, &serde_json::to_vec(&kept)?)?;
                kept
            }
            // They may be whole: a disk that is away, or rights that are others. Nobody is to move them for that.
            Err(why) if why.is::<io::Error>() => {
                return Err(why.context(format!("{} cannot be opened", path.display())));
            }
            Err(why) => {
                log!(Error, "{} cannot be read, and stays as it is: {why:#}", path.display());
                let _ = UNREADABLE.set((path, Time::now()));
                // What it takes over goes on under the name of these, and it takes over once.
                if before.is_some() {
                    check().map_err(error::Error::into_anyhow)?;
                }
                return Self::of(&Kept { sealed: seal_key()?, ..Kept::make()? });
            }
        };
        let last = kept.clone();
        if let Some(Former { own, sealed, push }) = before {
            let own = own.unwrap_or(kept.own);
            if own != last.own && is_known {
                bail!("devices or a group know this core by a name of its own, so it cannot take that of another one");
            }
            // The subscriptions of the devices that come in are to these.
            let push = push.filter(|_| !is_known).unwrap_or(kept.push);
            kept = Kept { own, sealed: sealed.unwrap_or(kept.sealed), push };
        }
        if kept.sealed.is_empty() {
            kept.sealed = seal_key()?;
        }
        if kept != last {
            write_private(&path, &serde_json::to_vec(&kept)?)?;
        }
        Self::of(&kept)
    }

    fn of(kept: &Kept) -> Result<Self> {
        let own = pair(&kept.own)?;
        let push = &BASE64.decode(&kept.push)?;
        let push = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, push, &SystemRandom::new())?;
        let public = format!("{BEGIN}{}{END}", BASE64.encode([&SPKI, own.public_key().as_ref()].concat()));
        let sealed = BASE64.decode(&kept.sealed)?.try_into().map_err(|_| anyhow!("a torn key"))?;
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

/// The keys of the Boite that this one takes over from.
pub struct Former {
    /// None for one that no device with a key and no other machine ever knew.
    own: Option<String>,
    /// The one machines sealed for, if it was in a group.
    sealed: Option<String>,
    push: Option<String>,
}

impl Former {
    /// Its files have them between two lines, and its journal those that push services know, `push`. One that is not
    /// there is none. One that makes no sense is not: this core would be another machine for good.
    pub fn read(folder: &Path, push: Option<(String, String)>) -> Result<Self> {
        let read = |name: &str, key: fn(String) -> Result<String>| {
            let path = folder.join(name);
            let text = match fs::read_to_string(&path) {
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                text => text.map_err(Into::into),
            };
            let key = text.and_then(|text| key(text.lines().filter(|line| !line.starts_with('-')).collect()));
            key.map(Some).with_context(|| {
                format!(
                    "{} cannot be read. Other devices and machines know this one by it: put it right, or move it away \
                     and pair them again.",
                    path.display()
                )
            })
        };
        let own = read("coordination-key.pem", |own| pair(&own).map(|_| own))?;
        // Its last 32 bytes, after what says which kind it is.
        let last = |key| Ok(BASE64.encode(BASE64.decode(key)?.last_chunk::<32>().context("a torn key")?));
        let sealed = read("group-box-key.pem", last)?;
        // Nobody can put these right in a journal. Each device asks for its notifications again.
        let push = push.and_then(|(public, private)| {
            let (public, private) = (BASE64_URL.decode(public).ok()?, BASE64_URL.decode(private).ok()?);
            let whole = [&P256[..], &private, &P256_PUBLIC, &public].concat();
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &whole, &SystemRandom::new()).ok()?;
            Some(BASE64.encode(whole))
        });
        Ok(Self { own, sealed, push })
    }

    /// That machine and no other.
    pub fn named(self) -> Result<Self> {
        ensure!(self.own.is_some(), "that machine has no key to take");
        Ok(self)
    }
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
