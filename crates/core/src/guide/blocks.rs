//! The words of Boite to its agents, block by block: the ones a person may write another way in Settings, or empty.

use crate::{error::Result, settings::settings, store::Db};
use std::{collections::BTreeMap, sync::LazyLock};

/// Each block after its name, in the order that Settings lists them. The card there has the same words, from
/// `packages/contracts/src/boite-instructions.ts`, whose test holds the two together.
static BLOCKS: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
    let named = include_str!("blocks.txt").strip_prefix('[').into_iter().flat_map(|blocks| blocks.split("\n["));
    named.filter_map(|block| block.split_once("]\n")).map(|(name, text)| (name, text.trim_end())).collect()
});

/// Their names.
pub fn names() -> impl Iterator<Item = &'static str> {
    BLOCKS.iter().map(|(name, _)| *name)
}

/// The blocks as the owner wants them.
#[derive(Default)]
pub struct Words(BTreeMap<String, String>);

impl Words {
    pub fn of(db: &Db) -> Result<Self> {
        Ok(Self(settings(db)?.boite_instructions.unwrap_or_default()))
    }

    /// The words of one, or nothing once it was emptied.
    pub fn get(&self, name: &str) -> &str {
        let own = || BLOCKS.iter().find(|(known, _)| *known == name).map(|(_, text)| *text);
        self.0.get(name).map(String::as_str).or_else(own).unwrap_or_default()
    }

    /// The words of several with `end` after each, without those that were emptied.
    pub fn several<'a>(&self, names: impl IntoIterator<Item = &'a str>, end: &str) -> String {
        let texts = names.into_iter().map(|name| self.get(name)).filter(|text| !text.is_empty());
        texts.map(|text| format!("{text}{end}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_takes_the_place_of_a_block_and_an_empty_one_leaves_nothing() {
        let own = [("agent.intro".into(), "Mine.".into()), ("agent.where".into(), String::new())];
        let words = Words(own.into());
        let told = words.several(["agent.intro", "agent.where", "agent.desktop"], "\n");
        assert_eq!(told, "Mine.\nRun GUI apps with `boite desktop help`.\n");
        assert_eq!((names().count(), names().next()), (40, Some("every.shortAnswers")));
        assert!(names().all(|name| !Words::default().get(name).is_empty()));
    }
}
