//! A page of our own that is no tab and that nobody sees, alone in what shares no cookie with any other.

use crate::{
    kit::{Evaluated, given},
    wire::Session,
};
use anyhow::Result;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// It goes when this does, with whatever it opened.
pub struct Room {
    pub(crate) session: Session,
    pub(crate) root: Session,
    /// What its cookies are apart in.
    pub(crate) context: String,
}

impl Room {
    /// Runs a script in it that answers soon.
    pub async fn evaluate<T: DeserializeOwned>(&self, script: &str) -> Result<T> {
        read(given(&self.session, asked(script)).await?)
    }

    /// The same, for one that takes as long as it takes.
    pub(crate) async fn run<T: DeserializeOwned>(&self, script: &str) -> Result<T> {
        read(self.session.wait("Runtime.evaluate", asked(script)).await?)
    }

    pub(crate) fn leave(&self) {
        drop(self.root.send("Target.disposeBrowserContext", json!({ "browserContextId": self.context })));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.leave();
    }
}

fn asked(script: &str) -> Value {
    json!({ "expression": script, "awaitPromise": true, "returnByValue": true })
}

fn read<T: DeserializeOwned>(answer: Evaluated) -> Result<T> {
    Ok(serde_json::from_value(answer.read()?.value())?)
}
