//! What crosses for a mochi, in the shape that the Boite before this one reads and writes: the mochi itself, the
//! files of its folder ahead of it in pieces, and what the machine it comes to answers.

use super::{brain, offer::History};
use crate::error::{Error, Result, refuse};
use api::{
    MochiId, Time,
    mochis::{Notify, Rights, Standing},
    moves::Left,
    routines::{Builtin, Schedule},
    threads::PermissionMode,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The most a mochi may weigh without its folder.
pub const WHOLE: usize = 180_000;
pub const FACTS: usize = 100;
/// How much of its files goes in one request.
pub const PIECE: usize = 120_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parcel {
    pub v: u8,
    pub request_id: String,
    pub from: From,
    pub profile: Profile,
    pub settings: Option<Settings>,
    /// The files of a Boite that sends no folder.
    pub brain: Map<String, Value>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub tree: Option<Tree>,
    pub routines: Vec<Routine>,
    pub history: History,
    pub facts: Vec<Fact>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub left: Option<Left>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct From {
    pub core_id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: MochiId,
    pub name: String,
    pub domain: String,
    pub instructions: String,
    pub avatar: String,
    pub status: Standing,
    /// One that every Boite had of its own.
    #[serde(default, skip_serializing_if = "api::none")]
    pub builtin: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub notify: Option<Notify>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub watch_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub rights: Option<Rights>,
    #[serde(default)]
    pub project_ids: Vec<String>,
    /// The bytes of the picture it wears, if there is room.
    #[serde(default, skip_serializing_if = "api::none")]
    pub picture: Option<String>,
    pub selection: Selection,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub auto_memory: bool,
    #[serde(default = "yes")]
    pub nightly_tidy: bool,
    pub event_wakes: bool,
    #[serde(default)]
    pub add_projects: bool,
    pub daily_budget_usd: Option<f64>,
    pub subagents: Subagents,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagents {
    pub enabled: bool,
    pub paused: bool,
    pub any_model: bool,
}

/// Its folder: the print of the list of its files, how many they are and what they weigh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub manifest: String,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub name: String,
    pub prompt: String,
    pub schedule: Schedule,
    pub enabled: bool,
    /// It ran on the only date it had.
    pub spent: bool,
    #[serde(default, skip_serializing_if = "api::none")]
    pub check: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub builtin: Option<Builtin>,
}

/// Something it was not told yet, and when that was written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub key: String,
    pub text: String,
    pub written: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    /// The files it has not got: nothing was made yet.
    Missing {
        missing: Vec<String>,
    },
    Here(Receipt),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub agent_id: MochiId,
    pub thread_id: String,
    pub project_ids: Vec<String>,
    pub group_projects: Vec<String>,
    /// The print of the folder it has whole.
    #[serde(default, skip_serializing_if = "api::none")]
    pub brain: Option<String>,
    /// It has the mochi, but not what changed since it was first sent.
    #[serde(default, skip_serializing_if = "api::none")]
    pub refused: Option<String>,
    /// It had it, and the mochi left since.
    #[serde(default, skip_serializing_if = "api::none")]
    pub gone: Option<bool>,
}

/// Either which of some files are there, or pieces of them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Files {
    pub v: u8,
    pub request_id: String,
    #[serde(default, skip_serializing_if = "api::none")]
    pub ask: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub pieces: Option<Vec<Piece>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Piece {
    pub sha: String,
    /// That of the whole file.
    pub size: u64,
    pub offset: u64,
    pub data: String,
}

/// The files that are there whole, and how far others are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Held {
    pub held: Vec<String>,
    pub at: BTreeMap<String, u64>,
}

fn is_request(id: &str) -> bool {
    !id.trim().is_empty() && id.chars().count() <= 160
}

impl Parcel {
    /// Refuses what no Boite would send. What a profile and a routine may be is checked where one is written.
    pub fn check(&self, from: &str) -> Result<()> {
        let wrong = |what: &str| Err(Error::Invalid(format!("bot.move.{what}")));
        if self.v != 2 || !self.brain.is_empty() {
            refuse!("bot.move: update Boite on the machine it comes from: this one takes a mochi with its whole folder")
        }
        if self.from.core_id != from {
            refuse!("bot.move.from.coreId: a machine moves only its own mochis");
        }
        if !is_request(&self.request_id) {
            return wrong("requestId: expected 1 to 160 characters");
        }
        if self.profile.status == Standing::Archived {
            return wrong("profile.status: expected active or paused");
        }
        if self.facts.len() > FACTS || self.facts.iter().any(|fact| fact.key.len() > 1_600 || fact.text.len() > 64_000)
        {
            return wrong("facts: too many, or one is too long");
        }
        if let Some(Tree { manifest, files, bytes }) = &self.tree
            && (!brain::is_print(manifest) || *files > brain::MOST || *bytes > brain::WHOLE)
        {
            return wrong("tree: expected the print of a list, its files and what they weigh");
        }
        self.history.check()
    }
}

impl Files {
    pub fn check(&self) -> Result<()> {
        let is_known = self.v == 1 && is_request(&self.request_id) && self.ask.is_some() != self.pieces.is_some();
        let prints: Vec<_> = self.ask.iter().flatten().chain(self.pieces.iter().flatten().map(|it| &it.sha)).collect();
        if !is_known || prints.len() > brain::MOST + 1 || !prints.iter().all(|sha| brain::is_print(sha)) {
            return Err(Error::Invalid("bot.move.files: expected the prints of files, or pieces of them".into()));
        }
        Ok(())
    }
}

impl Piece {
    pub fn read(&self) -> Result<Vec<u8>> {
        let data = BASE64_STANDARD.decode(&self.data).ok();
        let fits = |data: &Vec<u8>| {
            self.size <= brain::FILE
                && data.len() <= PIECE
                && self.offset.saturating_add(data.len() as u64) <= self.size
                && (self.size == 0 || !data.is_empty())
        };
        let data = data.filter(fits);
        data.ok_or_else(|| Error::Invalid("bot.move.files.pieces: expected bytes within the size of the file".into()))
    }
}

/// What each part of a parcel was, for whoever gets it a second time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prints {
    pub profile: String,
    pub settings: String,
    pub routines: String,
    pub facts: BTreeMap<String, Time>,
}

impl Parcel {
    pub fn prints(&self) -> Result<Prints> {
        Ok(Prints {
            profile: brain::print(&serde_json::to_vec(&self.profile)?),
            settings: brain::print(&serde_json::to_vec(&self.settings)?),
            routines: brain::print(&serde_json::to_vec(&self.routines)?),
            facts: self.facts.iter().map(|fact| (fact.key.clone(), fact.written)).collect(),
        })
    }
}
