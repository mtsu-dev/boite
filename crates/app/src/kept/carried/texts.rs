//! What was typed and is in no box: the texts set aside, and those of files that were not saved.

use super::{Old, thread};
use crate::{drafts, panel};
use serde_json::Value;

pub(super) fn take(old: &mut Old) {
    let aside = old.json("boite:composer-stash:v1");
    let texts = aside.as_object().into_iter().flatten().filter_map(|(key, text)| {
        let place = if key == "draft" { drafts::DRAFTS.to_string() } else { thread(key)?.to_string() };
        Some((place, text.as_str()?.to_string()))
    });
    drafts::bring(&old.folder, texts.collect());
    for (of, text) in old.family("boite:file-draft:v1:") {
        let of: Value = serde_json::from_str(&of).unwrap_or_default();
        // That of another machine too: no two conversations have one id.
        let there = |key: &str| serde_json::from_str::<Value>(key).ok()?[1].as_str()?.parse().ok();
        let place = of[0].as_str().and_then(|key| thread(key).or_else(|| there(key))).zip(of[1].as_str());
        if let Some((thread, path)) = place {
            // One that cannot be written down is lost, and the window opens.
            let _ = panel::bring(&old.folder, thread, path, text);
        }
    }
}
