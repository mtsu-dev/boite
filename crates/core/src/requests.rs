//! Requests of agents that may come twice, because the answer to the first was lost. What each made is kept for as long
//! as somebody may repeat it, and the same request gets that instead of a second one.

use crate::{
    error::{Error, Result, refuse},
    store::{Db, Tx},
    token, turns,
};
use serde_json::Value;
use std::fmt::Display;

/// What a request of this name was for.
pub struct Request {
    name: String,
    said: String,
}

impl Request {
    pub fn new(of: impl Display, id: &str, said: &Value) -> Result<Self> {
        if id.is_empty() || id.len() > 128 {
            return Err(Error::Invalid("requestId: expected 1 to 128 characters".into()));
        }
        Ok(Self { name: format!("{of}:{id}"), said: token::hash(said.to_string()) })
    }

    /// What the same request already made or changed.
    pub fn before(&self, db: &Db) -> Result<Option<String>> {
        let Some(made) = turns::made::<String>(db, Some(&self.name))? else { return Ok(None) };
        match made.split_once(' ') {
            Some((id, said)) if said == self.said => Ok(Some(id.into())),
            _ => {
                refuse!({ "field": "requestId", "expected": "a fresh id" }, "requestId already used for different content")
            }
        }
    }

    pub fn remember(&self, tx: &mut Tx, made: impl Display) -> Result<()> {
        turns::remember(tx, Some(&self.name), format!("{made} {}", self.said))
    }
}
