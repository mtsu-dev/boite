//! What each app says of itself: its language, the experiments it has on, and what it calls the settings. An agent reads
//! the app that its person used last. An experiment that only the apps have is asked for with a card too, which closes
//! once an app says that it was switched.
//!
//! Nothing of it outlives the core: an app says it again each time it connects.

use super::{asked, experiments};
use crate::{error::Result, hub::ClientId, store::Tx};
use api::{
    messages::SentFrom,
    settings::{AppSeen, Client, Language, Preferences, SettingAsk},
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

/// How many are remembered, to tell what changed when one comes back.
const KEPT: usize = 64;
/// The most names of settings, and the longest of them.
const LABELS: usize = 120;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    language: Language,
    /// Those that run in this build.
    experiments: Vec<&'static str>,
    pub labels: HashMap<String, String>,
}

impl App {
    /// What it said, if that makes sense. What this build does not know in it is left out: it may be newer.
    pub fn read(said: &Preferences) -> Result<Self> {
        let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        if !(8..=64).contains(&said.app.len()) || !said.app.bytes().all(is_letter) {
            crate::error::refuse!("app must be 8 to 64 letters, digits, dashes or underscores");
        }
        if said.labels.len() > LABELS {
            crate::error::refuse!("labels must map at most {LABELS} keys to names");
        }
        let label = |(key, name): (&String, &Value)| {
            // It lands within a line that an agent reads.
            let name = name.as_str()?.replace(|it: char| it.is_control() || "\u{2028}\u{2029}".contains(it), " ");
            let name: String = name.trim().chars().take(LABELS).collect();
            (asked::is_named(key) && !name.is_empty()).then(|| (key.clone(), name))
        };
        Ok(Self {
            id: said.app.clone(),
            language: said.language,
            experiments: experiments::of_an_app(|id| said.experiments.0.iter().any(|on| on == id)),
            labels: said.labels.iter().filter_map(label).collect(),
        })
    }

    pub fn has(&self, experiment: &str) -> bool {
        self.experiments.contains(&experiment)
    }
}

/// An app that is connected.
type Here = (Arc<App>, Option<SentFrom>);

#[derive(Default)]
pub struct Apps {
    here: HashMap<ClientId, Here>,
    /// The last word of each, across its connections. Who spoke last is at the end.
    known: Vec<Arc<App>>,
    last: Option<(ClientId, Here)>,
}

impl Apps {
    /// Keeps what an app says, and gives what it said before. `knows` is whether a client is still connected.
    pub fn hear(
        &mut self,
        client: ClientId,
        app: Arc<App>,
        from: Option<SentFrom>,
        knows: impl Fn(ClientId) -> bool,
    ) -> Option<Arc<App>> {
        self.here.retain(|client, _| knows(*client));
        let before = self.known.iter().position(|known| known.id == app.id).map(|at| self.known.remove(at));
        if self.known.len() == KEPT {
            self.known.remove(0);
        }
        self.known.push(app.clone());
        let here = (app, from);
        // A phone that comes back in a pocket does not take the place of an app that is open.
        let is_free = self.last.as_ref().is_none_or(|(last, _)| *last == client || !knows(*last));
        if is_free || before.as_ref().is_some_and(|before| *before != here.0) {
            self.last = Some((client, here.clone()));
        }
        self.here.insert(client, here);
        before
    }

    /// Its person writes there now.
    pub fn used(&mut self, client: ClientId) {
        if let Some(here) = self.here.get(&client) {
            self.last = Some((client, here.clone()));
        }
    }

    /// The one an agent reads.
    pub fn last(&self) -> Option<Arc<App>> {
        self.last.as_ref().map(|(_, (app, _))| app.clone())
    }

    pub fn seen(&self) -> Option<AppSeen> {
        let (_, (app, from)) = self.last.as_ref()?;
        let client = from.as_ref().map(|from| if from.client == "shell" { Client::Shell } else { Client::Pwa });
        let language = app.language;
        Some(AppSeen { language, device: from.as_ref().and_then(|from| from.device.clone()), client })
    }
}

/// Closes the cards about an experiment that this app has just switched, or that it no longer has as it was when it was
/// asked about: that was while it was away. Another app that simply has it otherwise closes nothing.
pub fn settle(tx: &mut Tx, app: &App, before: Option<&App>) -> Result<()> {
    asked::close(tx, |setting| {
        let SettingAsk::Change { key, previous, app: asked, .. } = setting else { return None };
        let id = key.strip_prefix("experiment.")?;
        let is_on = app.has(id);
        let is_switched = before.is_some_and(|before| before.has(id) != is_on);
        let was_away = asked.as_ref() == Some(&app.id) && *previous != json!(is_on);
        (is_switched || was_away).then(|| json!(is_on))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, language: Language) -> Arc<App> {
        Arc::new(App { id: id.into(), language, experiments: vec![], labels: HashMap::new() })
    }

    #[test]
    fn an_agent_reads_the_app_that_was_used_last() {
        let mut apps = Apps::default();
        let last = |apps: &Apps| apps.last().unwrap().id.clone();
        apps.hear(1, app("desktop", Language::Fr), None, |_| true);
        assert!(apps.hear(2, app("phone", Language::En), None, |_| true).is_none());
        assert_eq!(last(&apps), "desktop", "a phone that only connects");
        apps.used(2);
        assert_eq!(last(&apps), "phone");
        assert!(apps.hear(1, app("desktop", Language::En), None, |_| true).is_some());
        assert_eq!(last(&apps), "desktop", "it changed its language");
        apps.hear(3, app("phone", Language::En), None, |client| client != 1);
        assert_eq!(last(&apps), "phone", "the desktop is gone");
    }
}
