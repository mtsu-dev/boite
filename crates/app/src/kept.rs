//! What the window remembers from one opening to the next: how the list is shown, and what is tried. A file of its own,
//! beside what the core keeps.

use crate::{experiments::Experiments, order::Display};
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
    /// Those that are on.
    pub experiments: Experiments,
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
