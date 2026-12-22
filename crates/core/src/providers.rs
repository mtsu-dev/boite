//! Providers: the agents Boite can run, what their files say of them, and where this machine has them.

use crate::{
    error::{Error, Result, refuse},
    router::Routes,
};
use agents::{Env, Protocol};
use api::{Json, providers};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, env, path::Path};

macro_rules! shipped {
    ($($name:literal)+) => {
        [$(include_str!(concat!("../../../packages/core/src/providers/shipped/", $name, ".json"))),+]
    };
}

const SHIPPED: [&str; 11] =
    shipped!("antigravity" "claude" "codex" "dsh" "grok" "hermes" "muse" "opencode" "opencode-v2" "pi" "vibe");
/// Repeats what it is told, for the tests. Its program is this one.
const ECHO: [&str; 1] = shipped!("echo");

/// Read once: an agent installed later shows at the next start.
pub struct Providers(Vec<Provider>);

pub struct Provider {
    pub id: String,
    pub name: String,
    /// `None` when this build does not speak it.
    pub protocol: Option<Protocol>,
    /// Its executable, `None` when this machine does not have it.
    pub program: Option<String>,
    pub args: Vec<String>,
    pub can: Can,
    env: HashMap<String, String>,
    /// Variables that keep an account of its own apart, with `{isolationDir}` for its folder.
    isolation: HashMap<String, String>,
    shown: Json<providers::Provider>,
}

/// The part of a file the core reads.
#[derive(Deserialize)]
struct File {
    id: String,
    name: String,
    protocol: Value,
    #[serde(default)]
    capabilities: Can,
    #[serde(default)]
    env: HashMap<String, String>,
    profiles: HashMap<String, Profile>,
}

/// What its agent can do, besides what its protocol says.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Can {
    pub images: bool,
    pub plan_mode: bool,
    pub approvals: bool,
}

#[derive(Default, Deserialize)]
struct Profile {
    executable: Vec<Place>,
    #[serde(default)]
    launch: Launch,
    #[serde(default)]
    env: HashMap<String, String>,
    #[serde(default)]
    isolation: HashMap<String, String>,
}

#[derive(Default, Deserialize)]
struct Launch {
    args: Vec<String>,
}

/// Where an executable may be: a `file`, a name to look up in the `path`, or the package `npm` installs it from.
#[derive(Deserialize)]
struct Place {
    kind: String,
    value: String,
    /// The only major version it is right for, when the same name has served two programs.
    major: Option<u32>,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<providers::List>(|view, _| {
        let loaded = view.app.providers.0.iter().map(|provider| provider.shown.clone()).collect();
        Ok(providers::Listing { loaded, rejected: vec![] })
    });
}

impl Providers {
    pub fn load(this: &Path) -> Self {
        let echo = env::var("BOITE_ECHO").is_ok_and(|on| on == "1");
        let files = SHIPPED.iter().map(|text| (text, None));
        let echo = ECHO.iter().filter(|_| echo).map(|text| (text, Some(this.to_string_lossy().into_owned())));
        Self(
            files
                .chain(echo)
                .map(|(text, program)| Provider::read(text, program).expect("a shipped file is right"))
                .collect(),
        )
    }

    pub fn get(&self, id: &str) -> Result<&Provider> {
        self.0.iter().find(|provider| provider.id == id).ok_or_else(|| Error::missing("agent", id))
    }

    pub fn available(&self) -> impl Iterator<Item = &Provider> {
        self.0.iter().filter(|provider| provider.is_available())
    }
}

impl Provider {
    fn read(text: &str, program: Option<String>) -> Result<Self> {
        let mut file = serde_json::from_str::<File>(text)?;
        let profile = file.profiles.remove(env::consts::OS).unwrap_or_default();
        let mut provider = Self {
            id: file.id,
            name: file.name,
            protocol: serde_json::from_value(file.protocol).ok(),
            program: program.or_else(|| profile.executable.iter().find_map(Place::find)),
            args: profile.launch.args,
            can: file.capabilities,
            env: file.env.into_iter().chain(profile.env).collect(),
            isolation: profile.isolation,
            shown: Json::trusted("{}".into()),
        };
        provider.shown = provider.show(serde_json::from_str(text)?)?;
        Ok(provider)
    }

    /// What a client receives: the fields of the file that it knows, and how this machine stands.
    fn show(&self, file: Map<String, Value>) -> Result<Json<providers::Provider>> {
        let told = ["id", "name", "shortName", "protocol", "models", "capabilities"];
        let mut shown: Map<_, _> = file.into_iter().filter(|(name, _)| told.contains(&name.as_str())).collect();
        let Value::Object(here) = json!({
            "source": "shipped",
            "available": self.is_available(),
            "enabled": true,
            "executable": self.program,
            "login": false,
            "alwaysIsolated": false,
            "install": null,
        }) else {
            unreachable!("an object")
        };
        shown.extend(here);
        Ok(Json::trusted(serde_json::to_string(&shown)?))
    }

    fn is_available(&self) -> bool {
        self.program.is_some() && self.protocol.is_some()
    }

    /// Its protocol and its executable, or why it cannot run.
    pub fn runnable(&self) -> Result<(Protocol, &str)> {
        match (self.protocol, &self.program) {
            (Some(protocol), Some(program)) => Ok((protocol, program)),
            (None, _) => refuse!("This version of Boite cannot run {} yet.", self.name),
            (_, None) => refuse!("{} is not installed on this machine.", self.name),
        }
    }

    /// The variables it starts with, for an account whose credentials live in `folder`.
    pub fn env(&self, folder: Option<&str>) -> Env {
        let shared = self.env.iter().filter_map(|(name, value)| Some((name, resolve(value)?)));
        let own =
            self.isolation.iter().filter_map(|(name, value)| Some((name, value.replace("{isolationDir}", folder?))));
        shared.chain(own).map(|(name, value)| (name.clone(), Some(value))).collect()
    }
}

impl Place {
    fn find(&self) -> Option<String> {
        match self.kind.as_str() {
            _ if self.major.is_some() => None,
            "path" => host::locate(&self.value).map(|path| path.to_string_lossy().into_owned()),
            "file" => resolve(&self.value).filter(|path| Path::new(path).is_file()),
            _ => None,
        }
    }
}

/// A value of a file with its `{places}` filled in, or `None` when it names one this machine does not have.
fn resolve(value: &str) -> Option<String> {
    let home = env::home_dir()?;
    let value = value.replace("{home}", &home.to_string_lossy());
    let unknown = ["{agentsDir}", "{npmRoot}", "{isolationDir}", "{shippedDir}"];
    (!unknown.iter().any(|place| value.contains(place))).then_some(value)
}
