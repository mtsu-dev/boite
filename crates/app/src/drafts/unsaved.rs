//! What the app of before kept in a file of its own, for words that the core did not take. They go with the rest of what
//! [waits](super::held), and that file is no more.

use super::held::{Held, adds};
use crate::vault;
use api::composer::{Input, Key, Record, Value};
use serde::Deserialize;
use serde_json::Value as Any;
use std::{
    io,
    path::{Path, PathBuf},
};

/// One box.
#[derive(Deserialize)]
struct Lost {
    key: Key,
    /// What the core had of it, to see what changed there since.
    base: Option<Record>,
    /// Nothing for one that was emptied.
    value: Option<Value>,
    /// What went to the core before, and which one it was to take the place of: it never said whether it took it.
    #[serde(default)]
    went: Vec<(u64, Input)>,
    /// Which prompts of those the person took back.
    #[serde(default)]
    withdrawn: Vec<String>,
}

impl From<Lost> for Held {
    fn from(Lost { key, base, mut value, went, withdrawn }: Lost) -> Self {
        let had = base.as_ref().and_then(|base| base.value.as_ref()).map_or(&[][..], |value| &value.input.queued);
        let is_there = |id: &str| had.iter().any(|item| item.id == id);
        // What the core did not have was sent, and has yet to go.
        let queued = value.as_mut().map(|value| std::mem::take(&mut value.input.queued)).unwrap_or_default();
        let (waits, leaving) = queued.into_iter().partition(|item| is_there(&item.id));
        value.iter_mut().for_each(|value| value.input.queued.clone_from(&waits));
        Self::found(key, base, value, (leaving, went, withdrawn))
    }
}

/// Moves what `old` has there. One that cannot be made out stays in it, under another name.
pub(super) async fn moves(old: &Path, file: &Path) -> io::Result<Option<PathBuf>> {
    let Some(text) = vault::read(old).await? else { return Ok(None) };
    let all: Vec<Any> = serde_json::from_slice(&text).unwrap_or_else(|_| vec![Any::Null]);
    let count = all.len();
    let all: Vec<Lost> = all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect();
    let unread = (all.len() < count).then(|| old.with_extension("unread.json"));
    if let Some(unread) = &unread {
        vault::write(unread, text).await?;
    }
    adds(file, all.into_iter().map(Held::from).collect()).await?;
    vault::remove(old).await?;
    Ok(unread)
}
