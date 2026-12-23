//! The efforts of each model of Muse. Its own list does not say them: they are in the catalog it keeps in its folder.

use super::MAKER;
use crate::read::{list, text};
use api::providers::Choice;
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

/// What a catalog can name. Anything else is not an effort that Muse takes.
const TIERS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

/// What the catalogs in the folder of Muse say of the models of one profile. One in another shape is skipped.
pub(super) fn efforts(home: &str, profile: &Value) -> BTreeMap<String, Vec<Choice>> {
    let files = fs::read_dir(Path::new(home).join("model-catalog")).into_iter().flatten().flatten();
    let mut files: Vec<_> = files.map(|file| file.path()).collect();
    files.retain(|file| file.extension().is_some_and(|kind| kind == "json"));
    files.sort();
    let read = |file: &_| serde_json::from_slice::<Value>(&fs::read(file).ok()?).ok();
    let catalogs = files.iter().filter_map(read).filter(|catalog| catalog["profile_id"] == *profile);
    catalogs.flat_map(|catalog| list(&catalog["rows"]).filter_map(row).collect::<Vec<_>>()).collect()
}

fn row(row: &Value) -> Option<(String, Vec<Choice>)> {
    if row["provider_id"] != MAKER || row["visibility"] != "visible" {
        return None;
    }
    let mut tiers: Vec<Choice> = vec![];
    for variant in list(&row["reasoning_effort_variants"]) {
        let tier = text(&variant["tier"]);
        if TIERS.contains(&&*tier) && tiers.iter().all(|known| known.id != tier) {
            let description = Some(text(&variant["description"])).filter(|text| !text.is_empty());
            tiers.push(Choice { description, ..Choice::named(&tier) });
        }
    }
    let id = row["model_id"].as_str().filter(|_| !tiers.is_empty())?;
    Some((id.into(), tiers))
}
