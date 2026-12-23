//! A mochi whose Boite, on one side, is older than the folders that move whole: its memory and its rules go as text in
//! the question itself, and nothing else of it can.

use super::{
    brain::{self, Manifest, PLAIN, Packed},
    parcel::{Parcel, Tree},
};
use crate::error::{Error, Result, refuse};
use serde_json::Value;
use std::{fs, path::Path};

/// Makes a parcel one that such a Boite reads.
pub fn fold(parcel: &mut Parcel, packed: &Packed) -> Result<()> {
    for (path, _, sha) in &packed.manifest.files {
        let Some(text) = packed.blobs.get(sha).and_then(|bytes| str::from_utf8(bytes).ok()) else {
            refuse!("{path} is not text, and the machine it goes to takes nothing else; update Boite there");
        };
        parcel.brain.insert(path.clone(), text.into());
    }
    (parcel.v, parcel.tree, parcel.left) = (1, None, None);
    Ok(())
}

/// Reads the parcel of such a Boite as one of today: its files wait in `folder` like those that came ahead.
pub fn unfold(parcel: &mut Parcel, folder: &Path) -> Result<()> {
    let mut files = vec![];
    fs::create_dir_all(folder)?;
    for (path, text) in std::mem::take(&mut parcel.brain) {
        let Value::String(text) = text else {
            return Err(Error::Invalid(format!("bot.move.brain.{path}: expected text")));
        };
        if !PLAIN.contains(&&*path) {
            return Err(Error::Invalid(format!("bot.move.brain.{path}: expected {}", PLAIN.join(", "))));
        }
        let sha = brain::print(text.as_bytes());
        fs::write(folder.join(&sha), &text)?;
        files.push((path, text.len() as u64, sha));
    }
    let list = Manifest::of(files);
    let bytes = serde_json::to_vec(&list)?;
    let manifest = brain::print(&bytes);
    fs::write(folder.join(&manifest), bytes)?;
    parcel.tree = Some(Tree { manifest, files: list.files.len(), bytes: list.bytes() });
    parcel.v = 2;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What a Boite wrote before folders moved whole.
    fn old(brain: Value) -> Parcel {
        let agent =
            json!({ "providerId": "echo", "model": null, "effort": null, "speed": null, "permissionMode": "default" });
        let profile = json!({ "id": api::MochiId::new(), "name": "Ada", "domain": "", "instructions": "", "avatar": "",
            "status": "active", "selection": agent });
        serde_json::from_value(json!({ "v": 1, "requestId": "mov_1", "from": { "coreId": "core_1", "name": "attic" },
            "profile": profile, "settings": null, "brain": brain, "routines": [], "facts": [],
            "history": { "messages": [], "omitted": 0 } }))
        .unwrap()
    }

    #[test]
    fn a_parcel_of_an_older_boite_is_one_of_today_and_back() {
        let folder = std::env::temp_dir().join(format!("boite-plain-{}", std::process::id()));
        let texts = json!({ "AGENTS.md": "Be brief.\n", "MEMORY.md": "" });
        let mut parcel = old(texts.clone());
        unfold(&mut parcel, &folder).unwrap();
        let tree = parcel.tree.clone().unwrap();
        assert_eq!((parcel.v, parcel.brain.len(), tree.files, tree.bytes), (2, 0, 2, 10));
        let list = Manifest::read(&fs::read(folder.join(&tree.manifest)).unwrap(), "linux").unwrap();
        let blobs = list.files.iter().map(|(.., sha)| (sha.clone(), fs::read(folder.join(sha)).unwrap())).collect();
        fold(&mut parcel, &Packed { manifest: list, print: tree.manifest, blobs }).unwrap();
        assert_eq!((parcel.v, parcel.tree, Value::Object(parcel.brain)), (1, None, texts));

        for brain in [json!({ "../MEMORY.md": "" }), json!({ "MEMORY.md": 1 })] {
            assert!(unfold(&mut old(brain), &folder).is_err());
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
