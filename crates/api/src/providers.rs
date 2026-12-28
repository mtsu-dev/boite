//! Providers: the agents Boite can run, each described by a file.

use crate::{
    AccountId,
    Audience::Everyone,
    DEVICE, Empty, Json, OWNER, Time,
    call::{events, methods},
    installs::ProviderParams,
    is_false, none,
    policy::{Block, Fault},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

methods! {
    List = "providers.list" (Empty) -> Listing, DEVICE;
    /// Reads every file again, and looks for the agents again.
    Reload = "providers.reload" (Empty) -> Listing, OWNER;
    SetEnabled = "providers.setEnabled" (SetEnabledParams) -> Listing, OWNER;
    AddLocal = "providers.addLocal" (LocalAgent) -> Added, OWNER;
    RemoveLocal = "providers.removeLocal" (ProviderParams) -> Listing, OWNER;
    Probe = "providers.probe" (ProbeParams) -> Catalog, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listing {
    pub loaded: Vec<Json<Provider>>,
    pub rejected: Vec<Fault>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetEnabledParams {
    pub provider_id: String,
    pub enabled: bool,
}

/// An agent of this machine that speaks ACP, and the command that starts it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalAgent {
    pub name: String,
    /// A name to find in `PATH`, or an absolute path.
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub provider_id: String,
    pub loaded: Vec<Json<Provider>>,
    pub rejected: Vec<Fault>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeParams {
    pub provider_id: String,
    pub account_id: AccountId,
    /// Ask the agent now, and wait for what it says.
    #[serde(default)]
    pub refresh: bool,
    /// Ask the agent, and answer with what is known meanwhile.
    #[serde(default)]
    pub revalidate: bool,
    /// The model that a conversation is on, for what its agent only says of it when it starts on it.
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
}

/// The models an agent offers an account, as of some moment.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub models: Json<Vec<Model>>,
    pub probed_at: Time,
}

events! {
    Updated = "providers.updated", |_| Everyone, DEVICE;
    Probed = "providers.probed", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Listing);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probed {
    pub provider_id: String,
    pub account_id: AccountId,
    pub models: Json<Vec<Model>>,
    pub probed_at: Time,
    /// The account has just been signed in.
    #[serde(default, skip_serializing_if = "none")]
    pub sign_in: Option<bool>,
}

/// What a client needs of a provider. Its file says more; the rest passes through as it is written.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub protocol: String,
    pub available: bool,
    pub enabled: bool,
    pub models: Vec<Model>,
    /// It has models that need no account.
    #[serde(default, skip_serializing_if = "none")]
    pub sign_in_optional: Option<bool>,
    /// How far the release that Boite can bring is, when there is one for this machine.
    #[serde(default, skip_serializing_if = "none")]
    pub install: Option<crate::installs::InstallState>,
    #[serde(default)]
    pub login: SignsIn,
    /// Its accounts never use the login that the person already has on the machine.
    #[serde(default)]
    pub always_isolated: bool,
    /// It can name the conversations.
    #[serde(default)]
    pub titles: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub experimental: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub deprecated: Option<Replaced>,
    /// The program that runs, once it is found.
    #[serde(default, skip_serializing_if = "none")]
    pub executable: Option<String>,
    /// `user` when the person wrote its file, `shipped` otherwise.
    #[serde(default)]
    pub source: String,
    /// The rule of the administrator that keeps it off.
    #[serde(default, skip_serializing_if = "none")]
    pub policy: Option<Block>,
}

/// How Boite begins the sign-in of an agent: `false` when it cannot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SignsIn {
    Never(bool),
    By { kind: SignInKind },
}

impl Default for SignsIn {
    fn default() -> Self {
        Self::Never(false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignInKind {
    Command,
    Acp,
    /// In a menu of its own, which takes a terminal.
    Terminal,
    /// With a code to write on a page.
    Device,
}

/// An agent that is no longer the one to choose.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replaced {
    #[serde(default, skip_serializing_if = "none")]
    pub replaced_by: Option<String>,
}

/// A model an agent offers, from its provider's file or from the agent itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default: bool,
    /// Kept for the conversations that use it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub legacy: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<Efforts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<Choice>,
    /// `false` for one that sees none, whatever its agent does.
    #[serde(default, skip_serializing_if = "none")]
    pub images: Option<bool>,
    /// The other names it answers to: those it had, and those that say its effort too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<Alias>,
    /// What it hears or watches, beside what it reads: `audio`, `video`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<String>,
    /// One that hands each request to another model, which is not known before.
    #[serde(default, rename = "virtual", skip_serializing_if = "none")]
    pub routes: Option<bool>,
    /// The pools of a gateway that one of its own models draws from, the first choice first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

/// The model of a name, and the alias when it is one. An id comes before an alias.
pub fn resolve<'a>(models: &'a [Model], id: &str) -> Option<(&'a Model, Option<&'a Alias>)> {
    let alias = |model: &'a Model| Some((model, Some(model.aliases.iter().find(|alias| alias.id == id)?)));
    let exact = models.iter().find(|model| model.id == id).map(|model| (model, None));
    exact.or_else(|| models.iter().find_map(alias))
}

/// Another name of a model, and the effort that name asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alias {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
}

/// How hard a model can be asked to think.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Efforts {
    pub levels: Vec<Choice>,
    #[serde(default, skip_serializing_if = "none")]
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
}

/// The speed of a model that an id names: the one with that id, or `priority` for `fast`, the id it had in older lists
/// of Codex and which a conversation, a profile or a preference may still hold.
pub fn tier<'a>(speeds: &'a [Choice], id: &str) -> Option<&'a Choice> {
    let named = |id: &str| speeds.iter().find(|speed| speed.id == id);
    named(id).or_else(|| named("priority").filter(|_| id == "fast"))
}

impl Choice {
    /// What an agent reads: the id, after the label if that says something else.
    pub fn shown(&self) -> String {
        match (self.id.trim(), self.label.trim()) {
            ("", label) => label.into(),
            (id, label) if label.is_empty() || label.eq_ignore_ascii_case(id) => id.into(),
            (id, label) => format!("{label} ({id})"),
        }
    }

    /// One that its agent gave no label.
    pub fn named(id: &str) -> Self {
        let label = match id {
            "xhigh" => "Extra high".into(),
            "extra-low" => "Extra low".into(),
            _ => id.get(..1).unwrap_or_default().to_uppercase() + id.get(1..).unwrap_or_default(),
        };
        Self { id: id.into(), label, description: None }
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, tier};

    #[test]
    fn a_speed_is_found_by_the_id_it_had() {
        let of = |ids: &[&str], id: &str| {
            let speeds = ids.iter().map(|id| Choice::named(id)).collect::<Vec<_>>();
            tier(&speeds, id).map(|tier| tier.id.clone())
        };
        let now = ["priority", "ultrafast"];
        assert_eq!(of(&now, "fast").as_deref(), Some("priority"));
        assert_eq!(of(&now, "ultrafast").as_deref(), Some("ultrafast"));
        assert_eq!(of(&["fast", "priority"], "fast").as_deref(), Some("fast"), "one that has it keeps it");
        assert_eq!((of(&["ultrafast"], "fast"), of(&now, "turbo"), of(&[], "fast")), (None, None, None));
    }
}
