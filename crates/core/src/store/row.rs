//! Records: a table each, a JSON document a row.

use super::Tx;
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Display;

pub trait Row: Serialize + DeserializeOwned {
    const TABLE: &'static str;
    /// What a person calls it, for the error that says it is gone.
    const NAME: &'static str;
    type Id: Display + Clone;

    fn id(&self) -> Self::Id;

    /// Tells the clients about the row that was just written, whose JSON is `json`. Whoever changes a row has
    /// nothing else to remember.
    fn written(&self, _json: String, _tx: &mut Tx) {}
}
