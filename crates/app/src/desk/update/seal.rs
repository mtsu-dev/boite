//! Whether a package is the one that Boite signed for the version it announces. The key signs the version with the
//! file, so nobody passes an old release for a new one.

use super::{
    Why,
    release::{Offer, read},
    sign,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{fs::File, path::Path};

pub fn check(file: &Path, offer: &Offer, ours: &str, key: &str) -> Result<(), Why> {
    File::open(file)?;
    let signed = lines(&offer.signature).ok_or(Why::Unsigned)?;
    let [_, packet, comment, _] = &signed[..] else { return Err(Why::Unsigned) };
    let packet = BASE64_STANDARD.decode(packet).ok().filter(|packet| packet.len() == 74).ok_or(Why::Unsigned)?;
    let public = lines(key).and_then(|lines| BASE64_STANDARD.decode(lines.get(1)?).ok()).unwrap_or_default();
    // Which key it is stands after the two letters of the algorithm.
    if public.get(2..10) != packet.get(2..10) {
        return Err(Why::Stranger);
    }
    sign::check(file, &offer.signature, key).map_err(|_| Why::Altered)?;
    // Only what is signed is read from here on.
    let version = comment.strip_prefix("trusted comment: ").into_iter().flat_map(|said| said.split('\t'));
    let version = version.filter_map(|part| part.strip_prefix("version:")).next();
    let signed = version.ok_or_else(|| Why::Odd("its signature names no version".into()))?;
    let (signed, wanted) = (read(signed.trim_start_matches('v'))?, read(&offer.version)?);
    match signed == wanted {
        true => Ok(()),
        false if signed < read(ours)? => Err(Why::Older(signed.to_string())),
        false => Err(Why::Another(signed.to_string())),
    }
}

/// Those of a signature or of a key.
fn lines(text: &str) -> Option<Vec<String>> {
    let text = String::from_utf8(BASE64_STANDARD.decode(text.trim()).ok()?).ok()?;
    Some(text.trim().lines().map(String::from).collect())
}
