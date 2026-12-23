//! OpenAI's Codex Computer Use, which comes with the ChatGPT app: where it is on this machine, and whether what is there
//! is theirs. Nothing of it is started before its signature is checked, but what says its version.
//!
//! Where to look, and what to check, come from codex-computer-use-mcp, MIT, Copyright (c) 2026 Thomas Mustier:
//! `THIRD_PARTY_NOTICES.md`.

pub use crate::os::computer::{find, watched};
use serde::Deserialize;
use std::path::PathBuf;

/// What is on this machine. Each path is the real one of a file that OpenAI signed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Found {
    pub version: String,
    pub parts: Parts,
}

/// What it is made of.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parts {
    /// The ChatGPT app brings a `codex` that speaks to the client of the other app.
    Macos {
        codex: PathBuf,
        app: PathBuf,
        client: PathBuf,
        /// The folder whose `computer-use` has the app. An older one is inside of ChatGPT itself.
        home: Option<PathBuf>,
    },
    /// A package of scripts drives a program.
    Windows { package: PathBuf, helper: PathBuf, codex: PathBuf },
}

impl Parts {
    /// The files that are other ones after an update.
    pub fn files(&self) -> [&PathBuf; 2] {
        match self {
            Self::Macos { codex, client, .. } => [codex, client],
            Self::Windows { helper, codex, .. } => [helper, codex],
        }
    }
}
