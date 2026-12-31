//! One agent: what its file says of it, what this machine has of it, and what it is started with.

use super::{
    Shelf,
    file::{File, Kind, Login, Profile},
    find::{Found, Places, Program, Search, Unsure},
    installs::Release,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    policy, token,
};
use agents::{Env, Protocol};
use api::{Json, policy::Block, providers};
use serde_json::{Map, Value, json};
use std::{
    env,
    ops::Deref,
    path::{Path, PathBuf},
};

/// One agent. What its file says is within reach of it.
pub struct Provider {
    file: File,
    /// What the file says of this system.
    pub profile: Profile,
    pub places: Places,
    /// The release in use, when Boite installed it. An error says what is wrong with it.
    pub release: Result<Option<Release>, String>,
    /// Where the file is, when it is the person's own.
    pub own: Option<PathBuf>,
    pub enabled: bool,
    /// `None` when this build does not speak it.
    pub protocol: Option<Protocol>,
    pub found: Found,
    /// The program of the person that its [linked account](crate::accounts::linked) runs.
    pub linked: Option<String>,
    /// What the program is started with, always.
    pub args: Vec<String>,
    pub shown: Json<providers::Provider>,
    /// Its file, to know another one from it.
    pub text: String,
}

impl Deref for Provider {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

/// Whether this core may use the agents of its machine. The tests turn it off, so that none of theirs is started.
pub fn is_on_host() -> bool {
    env::var("BOITE_HOST_AGENTS").as_deref() != Ok("0")
}

/// The file of a provider, before anything is looked for on this machine.
pub struct Source {
    /// Where it is, unless it came with this program.
    pub own: Option<PathBuf>,
    pub file: File,
    pub text: String,
}

impl Provider {
    /// The model that its file starts with. `None` while its agent has not said which there are.
    pub fn default_model(&self) -> Option<String> {
        let model = self.models.iter().find(|model| model.default).or(self.models.first())?;
        Some(model.id.clone())
    }

    pub fn new(
        app: &App,
        Source { own, mut file, text }: Source,
        switch: Option<bool>,
        linked: Option<String>,
        search: &Search,
        key: &str,
    ) -> Self {
        let shelf = Shelf::new(&app.dir, &file.id);
        let (release, folder) = match shelf.in_use() {
            Ok(Some((release, folder))) => (Ok(Some(release)), Some(folder)),
            Ok(None) => (Ok(None), None),
            Err(error) => (Err(error.problem().message), None),
        };
        let places = Places::new(folder.as_deref(), &app.program);
        let profile = file.profiles.remove(host::OS).unwrap_or_default();
        let said: Map<String, Value> = serde_json::from_str(&text).expect("it was just read");
        let enabled = switch.unwrap_or(said.get("experimental") != Some(&json!(true)));
        let protocol = api::from_value(&json!(file.speaks)).ok();
        // The echo is this program itself, unless its file names another.
        let is_here = file.speaks == "echo" && profile.executable.is_empty();
        let found = if is_here {
            let program = Program { path: app.program.to_string_lossy().into_owned(), script: None };
            Found { program: Some(program), ..Found::default() }
        } else if own.is_none() && file.speaks != "echo" && !is_on_host() {
            Found::default()
        } else {
            search.find(&profile, &places)
        };
        let script = found.program.iter().filter_map(|program| program.script.clone());
        let args = script.chain(profile.launch.args.iter().cloned()).collect();
        let shown = Json::trusted("{}".into());
        let mut provider =
            Self { file, profile, places, release, own, enabled, protocol, found, linked, args, shown, text };
        // A file may hold what only its owner reads. Its digest alone would let a device test guesses of it.
        let revision = token::hash(format!("{key}{}", Value::Object(said.clone())));
        provider.shown = provider.show(said, &revision[..16], folder.map(|folder| (folder, shelf.current())));
        provider
    }

    /// What a client receives: the fields of the file that it knows, and how this machine stands.
    fn show(
        &self,
        said: Map<String, Value>,
        revision: &str,
        release: Option<(PathBuf, PathBuf)>,
    ) -> Json<providers::Provider> {
        let told =
            ["id", "name", "shortName", "protocol", "models", "capabilities", "experimental", "deprecated"].as_slice();
        let mut shown: Map<_, _> = said.into_iter().filter(|(name, _)| told.contains(&name.as_str())).collect();
        let program = self.found.program.as_ref().filter(|_| !self.profile.executable.is_empty()).map(Program::shown);
        let program = program.or(self.linked.as_deref());
        // The next release has another folder, and the same link leads to it.
        let program = program.map(|program| {
            let inside = release.as_ref().and_then(|(folder, link)| {
                Some(link.join(Path::new(program).strip_prefix(folder).ok()?).to_string_lossy().into_owned())
            });
            inside.unwrap_or_else(|| program.into())
        });
        let mut here = json!({
            "source": if self.own.is_some() { "user" } else { "shipped" },
            "available": (self.found.program.is_some() || self.linked.is_some()) && self.protocol.is_some(),
            "executable": program,
            "login": self.login.as_ref().map_or(json!(false), |login| json!({ "kind": self.login_kind(login) })),
            "alwaysIsolated": self.isolation.always_isolated,
            "titles": self.protocol.is_some_and(Protocol::answers_bare),
            "descriptorRevision": revision,
        });
        if self.auth.optional {
            here["signInOptional"] = json!(true);
        }
        if self.speaks == "acp" && self.steers() {
            here["acpSteering"] = json!(true);
        }
        shown.extend(here.as_object().cloned().unwrap_or_default());
        Json::trusted(Value::Object(shown).to_string())
    }

    /// Whether an account of it holds the keys of several services: one that refuses leaves the others at work.
    pub fn has_many_logins(&self) -> bool {
        self.auth.optional || self.protocol == Some(Protocol::Pi) || self.is("hermes")
    }

    /// Whether its agent takes more while it works.
    pub fn steers(&self) -> bool {
        self.protocol.is_some_and(|protocol| protocol != Protocol::Acp) || self.id == "opencode-v2" || self.is("grok")
    }

    fn login_kind(&self, login: &Login) -> &'static str {
        match login {
            _ if self.speaks == "codex-appserver" => "device",
            Login { terminal: true, .. } => "terminal",
            Login { acp: Some(_), .. } => "acp",
            _ => "command",
        }
    }

    /// Its protocol and its program, or why it cannot run.
    pub fn runnable(&self) -> Result<(Protocol, &str)> {
        let program = match (&self.found.program, &self.linked) {
            (None, Some(linked)) => self.is_on().map(|()| linked)?,
            _ => &self.installed()?.path,
        };
        match self.protocol {
            Some(protocol) => Ok((protocol, program)),
            None => refuse!(
                { "says": "provider-unknown", "name": self.name },
                "This version of Boite cannot run {} yet.",
                self.name
            ),
        }
    }

    /// The version of its program, once it is known.
    pub fn version(&self) -> Option<&str> {
        let release = self.managed().map(|release| &*release.version);
        release.or_else(|| self.found.says())
    }

    /// The release in use, when Boite installed it.
    pub fn managed(&self) -> Option<&Release> {
        self.release.as_ref().ok()?.as_ref()
    }

    /// What has to be started to learn its version.
    pub fn asks(&self) -> Option<Unsure> {
        let found = self.found.program.clone().map(|program| (program, self.profile.update.version_args.clone()));
        found.or_else(|| self.found.unsure.clone())
    }

    /// Refuses when the administrator of this machine does not want it here.
    pub fn allowed(&self) -> Result<()> {
        let rules = policy::read();
        rules.agent(&self.id).map_or(Ok(()), |rule| Err(rules.refusal_about(rule, &self.id)))
    }

    /// Whether the person, or who runs this machine, wants nothing of it now.
    pub fn is_off(&self) -> bool {
        self.is_on().is_err()
    }

    pub fn is_on(&self) -> Result<()> {
        let (name, rules) = (&self.name, policy::read());
        let mut data = json!({ "providerId": self.id, "disabled": true });
        if let Some(rule) = rules.agent(&self.id) {
            let Block { policy, file } = rules.block(rule);
            (data["policy"], data["file"]) = (json!(policy), json!(file));
            return Err(Error::Away(format!("{name} is {}", rules.blocked(rule)), data));
        }
        if self.enabled {
            return Ok(());
        }
        // The interface looks for these words and says them in its own language.
        let off = format!("{name} is turned off on this machine. Turn it on in Settings > Providers to use it");
        Err(Error::Away(off, data))
    }

    pub fn installed(&self) -> Result<&Program> {
        self.is_on()?;
        if let Some(program) = &self.found.program {
            return Ok(program);
        }
        let away = format!("{} is not installed on this machine", self.name);
        let Some(script) = self.profile.script() else {
            let data =
                json!({ "says": "provider-absent", "name": self.name, "providerId": self.id, "executable": null });
            return Err(Error::Away(away + ".", data));
        };
        let script = script.display().to_string();
        let why = format!(
            "{away}: PATH has only the launcher script {script}, which Boite cannot start. Install the agent's own \
             program, or let Boite install it."
        );
        Err(Error::Away(why, json!({ "providerId": self.id, "executable": null, "launcherScript": script })))
    }

    /// Whether a command that starts with `name` is one of its program.
    pub fn is_named(&self, name: &str) -> bool {
        self.profile.executable.iter().any(|place| match place.kind {
            Kind::Path => place.value == name,
            Kind::Npm => place.value.split_once('#').is_some_and(|(_, program)| program == name),
            Kind::File => false,
        })
    }

    /// The variables it starts with, for an account whose credentials live in `folder`.
    pub fn env(&self, folder: Option<&str>) -> Env {
        let unset = self.profile.unset_env.iter().map(|name| (name.clone(), None));
        let shared = self.file.env.iter().chain(&self.profile.env);
        let shared = shared.filter_map(|(name, value)| Some((name.clone(), Some(self.places.fill(value)?))));
        let own = self.profile.isolation.iter().filter_map(|(name, value)| {
            Some((name.clone(), Some(self.places.fill(&value.replace("{isolationDir}", folder?))?)))
        });
        // The server of Antigravity brings a Python that looks for them in one place.
        let trusts = self.is("antigravity").then(host::certificates).flatten();
        let trusts = trusts.map(|file| ("SSL_CERT_FILE".into(), Some(file)));
        trusts.into_iter().chain(unset).chain(shared).chain(own).collect()
    }
}
