//! A client that lost an answer with its connection asks again under the same name, and nothing is made twice.

use crate::{
    error::{Error, Result},
    store::{Db, Tx},
    token, turns,
};
use serde::Serialize;
use serde_json::json;
use std::{fmt::Display, str::FromStr};

pub struct Request {
    id: String,
    /// Of what was asked: the same name for something else is a mistake.
    digest: String,
}

impl Request {
    pub fn new(kind: &str, id: &str, asked: &impl Serialize) -> Result<Self> {
        if !(1..=128).contains(&id.len()) {
            return Err(Error::Invalid("clientRequestId: expected 1 to 128 characters".into()));
        }
        Ok(Self { id: format!("{kind}/{id}"), digest: token::hash(serde_json::to_vec(asked)?) })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// What it made, the time before.
    pub fn made<T: FromStr>(&self, db: &Db) -> Result<Option<T>> {
        let Some(made) = turns::made::<String>(db, Some(&self.id))? else { return Ok(None) };
        let (id, digest) = made.split_once(' ').unwrap_or((&made, ""));
        if digest != self.digest {
            let message = "clientRequestId: this name was already used for another conversation.";
            let data = json!({ "field": "clientRequestId", "expected": "a new id for a different conversation" });
            return Err(Error::Because(message.into(), data));
        }
        Ok(id.parse().ok())
    }

    pub fn remember(&self, tx: &mut Tx, made: impl Display) -> Result<()> {
        turns::remember(tx, Some(&self.id), format!("{made} {}", self.digest))
    }
}
