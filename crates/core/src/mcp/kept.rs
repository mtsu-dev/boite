//! What is known of a server that does not run: an agent that starts asks what each one can do, and that wakes nobody.

use super::{
    link::{Link, Trouble},
    probe,
};
use crate::{
    App,
    error::{Error, Result as Told, log},
    store::Document,
};
use api::mcp::{Changed, Failure, Tool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The document about a server: what it said last. It goes with an edit.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Another one with each edit.
    pub edition: u64,
    /// The version of the protocol that `about` was asked for with.
    pub asked: Option<String>,
    pub about: Option<Value>,
    /// Everything it lists, by the method that asks for it.
    pub lists: BTreeMap<String, Vec<Value>>,
}

impl Kept {
    /// Its tools, if they are known, without what each one is for.
    pub fn tools(&self) -> Option<Vec<Tool>> {
        self.lists.get("tools/list").map(|tools| tools.iter().filter_map(probe::brief).collect())
    }
}

impl Document for Kept {
    const NAME: &str = "mcp";
    type Id = String;
}

/// The lists of the protocol: the method that asks for one, what it is called in the answer, and the ability it is of.
pub const LISTS: [(&str, &str, &str); 4] = [
    ("tools/list", "tools", "tools"),
    ("prompts/list", "prompts", "prompts"),
    ("resources/list", "resources", "resources"),
    ("resources/templates/list", "resourceTemplates", "resources"),
];

/// What a list is called in the answer to its method.
pub fn field(method: &str) -> Option<&'static str> {
    LISTS.iter().find(|(name, ..)| *name == method).map(|(_, field, _)| *field)
}

pub fn kept(app: &'static App, id: &str) -> Told<Kept> {
    app.read(|view| Kept::of(view, id.into()))
}

/// Writes down what a server said, unless it was edited since.
pub fn keep(app: &'static App, id: &str, edition: u64, change: impl FnOnce(&mut Kept)) -> Told<()> {
    app.write(|tx| {
        let mut kept = Kept::of(tx, id.into())?;
        if kept.edition != edition {
            return Ok(());
        }
        let before = kept.tools();
        change(&mut kept);
        if kept.tools() != before {
            // A page of a mochi shows them.
            tx.emit(&Changed {});
        }
        kept.put(tx, id.into())
    })
}

/// Reads again all that a server lists which runs: it may be another version of itself. Whether its tools are others.
pub async fn refresh(app: &'static App, id: &str, edition: u64, link: &Link) -> bool {
    let (mut lists, mut none) = (BTreeMap::new(), vec![]);
    for (method, field, ability) in LISTS {
        if !link.about["capabilities"][ability].is_object() {
            none.push(method);
        } else if let Ok(all) = link.all(method, field).await {
            lists.insert(method.to_string(), all);
        }
    }
    let mut is_other = false;
    let kept = keep(app, id, edition, |kept| {
        is_other = lists.contains_key("tools/list") && kept.lists.get("tools/list") != lists.get("tools/list");
        kept.lists.retain(|method, _| !none.contains(&method.as_str()));
        kept.lists.extend(lists);
    });
    kept.unwrap_or_else(|error| log!("mcp: {error:?}"));
    is_other
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        if let Error::Internal(error) = &error {
            log!("mcp: {error:?}");
        }
        Self::new(Failure::Unreachable, error.problem().message)
    }
}
