//! What the window remembers from one opening to the next: how the list is shown, and what is tried. A file of its own,
//! beside what the core keeps.

use crate::{experiments::Experiments, order::Display, panel::Layout, terminal::Decks, theme};
use api::ProjectId;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path};

const FILE: &str = "window.json";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The list is out of the way.
    pub hidden: bool,
    pub display: Display,
    pub folded: HashSet<ProjectId>,
    /// The projects as the person ordered them.
    pub order: Vec<ProjectId>,
    /// The categories that are folded, and the empty name for the projects that are in none.
    pub shut: HashSet<String>,
    /// Those that are on.
    pub experiments: Experiments,
    pub panel: Layout,
    pub shells: Decks,
    pub look: Looks,
}

/// What a person chose of how the window looks, on any page.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub language: Language,
    pub theme: Tone,
    /// Its place among the hues of the theme.
    pub accent: usize,
    /// In percent.
    pub zoom: u16,
}

impl Default for Looks {
    fn default() -> Self {
        Self { language: Language::System, theme: Tone::System, accent: theme::ACCENT, zoom: 100 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    English,
    French,
}

impl Kept {
    /// As it was left, or as it is the first time.
    pub fn read(folder: &Path) -> Self {
        fs::read(folder.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> anyhow::Result<()> {
        Ok(fs::write(folder.join(FILE), serde_json::to_vec(self)?)?)
    }
}
