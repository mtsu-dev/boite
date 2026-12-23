//! Whether whoever ships Boite signed a file: minisign's four lines, in base64 as Tauri writes them.

use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use blake2::{Blake2b512, Digest};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde_json::Value;
use std::{fs::File, io, path::Path};

/// The settings of the desktop app hold the key: one for every Boite.
const APP: &str = include_str!("../../../../apps/shell/src-tauri/tauri.conf.json");

const NAMED: &str = "trusted comment: ";

/// The two lines of a public key, in base64.
pub fn key() -> Result<String> {
    let app: Value = serde_json::from_str(APP)?;
    Ok(app["plugins"]["updater"]["pubkey"].as_str().context("the desktop app has no key")?.into())
}

/// Reads the whole file: nothing of it is believed before.
pub fn check(file: &Path, signature: &str, key: &str) -> Result<()> {
    let mut hash = Blake2b512::new();
    io::copy(&mut File::open(file)?, &mut hash)?;
    verify(&hash.finalize(), signature, key)
}

fn verify(digest: &[u8], signature: &str, key: &str) -> Result<()> {
    let odd = || anyhow!("Update signature has an invalid Minisign packet or signing key");
    let (key, signature) = (lines(key).ok_or_else(odd)?, lines(signature).ok_or_else(odd)?);
    let key = key.get(1).and_then(|line| BASE64_STANDARD.decode(line).ok()).ok_or_else(odd)?;
    let [_, packet, comment, seal] = &signature[..] else { return Err(odd()) };
    let (packet, seal) = (BASE64_STANDARD.decode(packet)?, BASE64_STANDARD.decode(seal)?);
    let comment = comment.strip_prefix(NAMED).ok_or_else(odd)?;
    // Which algorithm, whose key, then the signature. `ED` signs the digest, as every release here does.
    let is_right = key.len() == 42 && packet.len() == 74 && key.starts_with(b"Ed") && packet.starts_with(b"ED");
    ensure!(is_right && key[2..10] == packet[2..10], odd());
    let (key, signed) = (UnparsedPublicKey::new(&ED25519, &key[10..]), &packet[10..]);
    let is_signed = key.verify(digest, signed).and_then(|()| {
        // The comment names the file and when it was signed.
        key.verify(&[signed, comment.as_bytes()].concat(), &seal)
    });
    is_signed.map_err(|_| anyhow!("Update signature verification failed; the installation was left unchanged"))
}

fn lines(text: &str) -> Option<Vec<String>> {
    let text = String::from_utf8(BASE64_STANDARD.decode(text.trim()).ok()?).ok()?;
    Some(text.trim().lines().map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_signs_its_own_file_and_no_other() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = |id: &[u8; 8]| {
            let bytes = [b"Ed", &id[..], pair.public_key().as_ref()].concat();
            BASE64_STANDARD.encode(format!("untrusted comment: a key\n{}\n", BASE64_STANDARD.encode(bytes)))
        };
        let digest = Blake2b512::digest(b"the archive");
        let sign = |comment: &str, sealed: &str| {
            let signed = pair.sign(&digest);
            let packet = BASE64_STANDARD.encode([b"ED", &b"12345678"[..], signed.as_ref()].concat());
            let seal = pair.sign(&[signed.as_ref(), sealed.as_bytes()].concat());
            let seal = BASE64_STANDARD.encode(seal);
            BASE64_STANDARD.encode(format!("untrusted comment: one\n{packet}\n{NAMED}{comment}\n{seal}\n"))
        };
        let good = sign("file:a.zip", "file:a.zip");
        verify(&digest, &good, &public(b"12345678")).unwrap();
        let failed = |digest: &[u8], signature: &str, key: &[u8; 8]| {
            verify(digest, signature, &public(key)).unwrap_err().to_string()
        };
        assert!(failed(&Blake2b512::digest(b"another"), &good, b"12345678").contains("verification failed"));
        assert!(failed(&digest, &sign("file:a.zip", "file:b.zip"), b"12345678").contains("verification failed"));
        assert!(failed(&digest, &good, b"87654321").contains("signing key"));
        assert!(failed(&digest, "bm90aGluZw==", b"12345678").contains("signing key"));
    }

    /// What the nightly of 22 December 2026 published for its server, with the digest of that archive.
    #[test]
    fn the_key_of_the_app_signed_a_release_of_today() {
        let digest = concat!(
            "bd8f3651402ed3e466aa2d0b2fdd9716a3455675e206a23a5454f123e53775de",
            "744c02bc554ef230a87180d7e8749a9612f05443331501f273eecd04b4affd2d"
        );
        let digest: Vec<u8> = (0..64).map(|at| u8::from_str_radix(&digest[at * 2..at * 2 + 2], 16).unwrap()).collect();
        let signature = concat!(
            "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRVlR0czA1Z2Fzc1RUM2JoMHhEcG03",
            "NFl6UFVtazE4MXhwV0lBVXg0OXU3T1M3dUFpLyt2SEN6UzJQakNlOUx1aTMwaE9NbGxPa2JEL2dhdm5nSzhEb1Ezbk92Y0k3T1FJ",
            "PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3OTM2MDcyCWZpbGU6Ym9pdGUtc2VydmVyXzIuMi4wLW5pZ2h0bHkuMjAy",
            "NjEyMjIuMV94NjQuemlwCXZlcnNpb246Mi4yLjAtbmlnaHRseS4yMDI2MTIyMi4xCmk2MlZKZjNWalVnT0ZteHNTRE0xWlJoaWRj",
            "cnpFTTdJV0tyNWNBdysvLzl2M2tUQjgvVTFUeStlN2hDYmtZWVZaYWhZSW1oOFoxdjFiSWZoNUlSVUR3PT0K"
        );
        verify(&digest, signature, &key().unwrap()).unwrap();
        assert!(verify(&digest[..63], signature, &key().unwrap()).is_err());
    }
}
