//! The profiles of the browser of the agents.

use crate::{
    none,
    rules::{ProfileId, ProfileName, UserAgent},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfile {
    pub id: ProfileId,
    pub name: ProfileName,
    #[serde(default, skip_serializing_if = "none")]
    pub engine: Option<Engine>,
    #[serde(default, skip_serializing_if = "none")]
    pub user_agent: Option<BrowserUserAgent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    App,
    Chrome,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserUserAgent {
    pub mode: UserAgentMode,
    pub value: UserAgent,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UserAgentMode {
    Suffix,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuiltinProfiles {
    #[serde(skip_serializing_if = "none")]
    pub default: Option<BuiltinProfile>,
}

impl BuiltinProfiles {
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuiltinProfile {
    #[serde(skip_serializing_if = "none")]
    pub engine: Option<Engine>,
}
