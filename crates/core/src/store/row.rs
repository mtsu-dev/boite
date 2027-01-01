//! Records: a table each, a JSON document a row.

use super::{Kept, Tx};
use crate::error::Result;
use serde::{Serialize, de::DeserializeOwned};
use std::{fmt::Display, iter::repeat_n};

pub trait Row: Serialize + DeserializeOwned {
    const TABLE: &'static str;
    /// What a person calls it, for the error that says it is gone.
    const NAME: &'static str;
    type Id: Display + Clone;
    /// Its JSON is filled up with spaces to a multiple of so many bytes. SQLite writes a row again in its place, and of
    /// that only the pages that changed, as long as it is as long as it was. For one that is large and written often.
    const ROOM: usize = 1;

    fn id(&self) -> Self::Id;

    /// What the journal keeps of it.
    fn json(&self) -> Result<String> {
        let mut json = serde_json::to_string(self)?;
        json.extend(repeat_n(' ', json.len().next_multiple_of(Self::ROOM.max(1)) - json.len()));
        Ok(json)
    }

    /// The one that the change under way has, for a row that it asks for again and again.
    fn kept(_id: &Self::Id, _by: &Kept) -> Option<Self> {
        None
    }

    fn keep(&self, _by: &Kept) {}

    /// Tells the clients about the row that was just written, whose JSON is `json`. Whoever changes a row has
    /// nothing else to remember.
    fn written(&self, _json: String, _tx: &mut Tx) {}
}
