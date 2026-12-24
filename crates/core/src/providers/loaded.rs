//! The agents that the files of Boite and of the person describe, as this machine has them.

use super::{
    Provider, file,
    find::{Search, Versions},
    local,
    provider::Source,
};
use crate::{App, accounts::linked, error::log, logs::story};
use api::{logs::Level, policy::Fault};
use serde_json::json;
use std::{collections::BTreeMap, env, path::Path, sync::Arc};

macro_rules! shipped {
    ($($name:literal)+) => {
        [$(($name, include_str!(concat!("../../../../packages/core/src/providers/shipped/", $name, ".json")))),+]
    };
}

const SHIPPED: [(&str, &str); 11] =
    shipped!("antigravity" "claude" "codex" "dsh" "grok" "hermes" "muse" "opencode" "opencode-v2" "pi" "vibe");
/// Repeats what it is told, for the tests. Its program is this one.
const ECHO: [(&str, &str); 1] = shipped!("echo");

#[derive(Default)]
pub struct Loaded {
    pub all: Vec<Arc<Provider>>,
    pub rejected: Vec<Fault>,
}

impl Loaded {
    /// `linked` is the program that an [account](linked) of the person's own runs.
    pub fn read(app: &App, switches: &BTreeMap<String, bool>, versions: &Versions, linked: Option<&String>) -> Self {
        let mut loaded = Self::default();
        let (search, key) = (Search::new(versions), local::key(app));
        let echo = env::var("BOITE_ECHO").is_ok_and(|on| on == "1");
        let shipped = SHIPPED.iter().chain(ECHO.iter().filter(|_| echo));
        let shipped = shipped.map(|(name, text)| (None, format!("{name}.json"), text.to_string()));
        let own = local::files(app).map(|(path, text)| (Some(path.clone()), path.to_string_lossy().into_owned(), text));
        for (own, name, text) in shipped.chain(own) {
            let read = file::read(&name, &text).and_then(|file| {
                let Some(other) = loaded.all.iter().find(|provider| provider.id == file.id) else { return Ok(file) };
                let (expected, message) = if other.own.is_none() {
                    (
                        "an id no shipped provider already uses",
                        format!("a shipped provider already owns the id {}", file.id),
                    )
                } else {
                    ("an id no other descriptor uses", format!("the id {} is already loaded", file.id))
                };
                Err(Fault { file: name, field: "id".into(), expected: expected.into(), message })
            });
            match read {
                Ok(file) => {
                    let switch = switches.get(&file.id).copied();
                    let linked = linked.filter(|_| linked::is_for(&file.id, None)).cloned();
                    let provider = Provider::new(app, Source { own, file, text }, switch, linked, &search, &key);
                    loaded.all.push(Arc::new(provider));
                }
                Err(rejected) => loaded.rejected.push(rejected),
            }
        }
        loaded
    }
}

/// What the log says of each agent, to say only what changed.
#[derive(Default)]
pub struct Heard {
    all: BTreeMap<String, String>,
    rejected: usize,
}

impl Heard {
    pub fn tell(&mut self, now: &Loaded) {
        let is_gone = |id: &String| !now.all.iter().any(|provider| provider.id == *id);
        for (id, _) in self.all.extract_if(.., |id, _| is_gone(id)) {
            log!(Info, "Provider {id} is no longer loaded");
        }
        for provider in &now.all {
            let is = is(provider);
            let before = self.all.insert(provider.id.clone(), is.clone());
            if before.as_ref() != Some(&is) {
                log!(Info, "Provider {} is {is}", provider.id);
            }
        }
        let rejected = now.rejected.len();
        if rejected != self.rejected && rejected > 0 {
            let message = format!("{rejected} provider descriptors were rejected; Settings > Providers lists why");
            story::told(Level::Warn, "providers", "provider.rejected", message, json!({ "rejected": rejected }));
        }
        self.rejected = rejected;
    }
}

/// How this machine stands with an agent, and the name of its program without where it is.
fn is(provider: &Provider) -> String {
    let is = match (provider.is_on(), &provider.found.program) {
        (Err(_), _) => "off",
        (_, Some(_)) => "available",
        (_, None) => "missing",
    };
    let Some(program) = &provider.found.program else { return is.into() };
    let name = Path::new(program.shown()).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let version = provider.found.says().map_or(String::new(), |version| format!(" {version}"));
    format!("{is}, program {name}{version}")
}
