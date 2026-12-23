//! The plugins that Boite recommends, each in a version that was reviewed, and where newer ones are published.

use super::{
    manifest::{Checked, Place},
    source,
};
use api::plugins::{Manifest, UpdateSource};
use serde_json::{Map, Value};
use std::{env, fs, sync::OnceLock};

/// The same list as the TypeScript core has, for as long as there are two.
const LIST: &str = include_str!("../../../../packages/core/src/plugins/recommended.json");

pub struct Entry {
    pub manifest: Manifest,
    pub updates: Option<UpdateSource>,
}

pub fn all() -> &'static [Entry] {
    static ALL: OnceLock<Vec<Entry>> = OnceLock::new();
    ALL.get_or_init(|| {
        // For the tests, which have no part in the releases of others.
        let other = env::var_os("BOITE_RECOMMENDED").filter(|_| cfg!(debug_assertions));
        let list = other.map_or_else(|| LIST.into(), |file| fs::read_to_string(file).expect("the list of the test"));
        read(&list).unwrap_or_else(|rejected| panic!("{}", rejected.message))
    })
}

pub fn of(id: &str) -> Option<&'static Entry> {
    all().iter().find(|entry| entry.manifest.id == id)
}

fn read(list: &str) -> Checked<Vec<Entry>> {
    let place = Place { file: "recommended.json", within: "", is_dev: false };
    let wrong = |error: &dyn std::fmt::Display| place.refusal("(file)", "a list of manifests", &error.to_string());
    let list: Vec<Map<String, Value>> = serde_json::from_str(list).map_err(|error| wrong(&error))?;
    list.into_iter()
        .map(|mut entry| {
            let updates = entry.remove("updates");
            let manifest = place.manifest(&Value::Object(entry))?;
            let updates = updates.map(|updates| {
                let of = |key: &str| updates[key].as_str().unwrap_or_default();
                let asked = source::asked(of("repository"), Some(of("ref")));
                asked.map(|asked| UpdateSource { url: asked.url, at: asked.at })
            });
            Ok(Entry { manifest, updates: updates.transpose().map_err(|error| wrong(&error.problem().message))? })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_is_recommended_is_as_a_manifest_has_to_be() {
        let all = read(LIST).unwrap_or_else(|rejected| panic!("{}", rejected.message));
        assert!(all.iter().all(|entry| entry.updates.as_ref().is_some_and(|from| from.at == "main")));
    }
}
