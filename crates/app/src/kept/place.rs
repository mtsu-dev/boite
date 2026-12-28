//! Where a person was when the window closed: the next one opens there.

use crate::pages::Page;
use api::{ProjectId, ThreadId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    /// None for this computer.
    pub machine: Option<Known>,
    pub on: On,
}

/// A machine as it is said before this computer names those of its group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub core: String,
    pub name: String,
    pub os: String,
}

/// A machine that the app before this window reached.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Past {
    /// Empty for one that was paired before it said it.
    pub core: String,
    pub name: String,
    pub address: String,
}

impl Past {
    /// Its address for one without a name.
    pub fn called(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }

    /// Whether it is the machine of this key.
    pub fn is(&self, core: &str) -> bool {
        !core.is_empty() && self.core == core
    }

    pub fn under(&self) -> &str {
        if self.name.is_empty() { "" } else { &self.address }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum On {
    /// Where a new conversation begins.
    #[default]
    Home,
    /// One that is written and not sent. The first of its project has no name of its own.
    Draft(Option<ProjectId>, Option<String>),
    Thread(ThreadId),
    Activity,
    Incidents,
    People,
    Settings(Page),
}
