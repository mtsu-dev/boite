//! Asking an agent which version it is, and whoever publishes it which one is the last.

use super::{apt, npm, words};
use crate::{
    App,
    error::{Error, Result, refuse},
    gateway,
    providers::{
        Provider, find,
        find::{Program, behind, unwrapped},
        installs,
        newest::version_in,
        reload, remember,
    },
};
use host::{Spec, capture};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::{process::Command, task::spawn_blocking};

/// How long a question may take.
pub const PATIENCE: Duration = Duration::from_secs(20);
/// How much of an answer is read.
const LARGEST: usize = 1 << 20;

/// A program to run in the name of an agent.
#[derive(Clone)]
pub struct Call {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, Option<String>)>,
    /// What a failure calls it.
    pub label: String,
}

impl Call {
    /// The agent itself, as it is installed: some updaters read how from what their launcher sets.
    pub fn own(provider: &Provider, program: &Program, args: &[String]) -> Self {
        // An updater that runs npm has it replace this very copy, whatever prefix npm is set to.
        let npm = npm::Package::of(&unwrapped(program.shown())).into_iter().flat_map(|package| package.env());
        let own = provider.found.update_env.iter().map(|(name, value)| (name.clone(), Some(value.clone())));
        Self {
            program: program.path.clone(),
            args: program.script.iter().chain(args).cloned().collect(),
            env: npm.chain(own).collect(),
            label: args.join(" "),
        }
    }

    /// What the core inherited from an agent that started it is none of an updater's business.
    fn env(&self) -> impl Iterator<Item = (String, Option<String>)> {
        let secrets = gateway::VARIABLES.into_iter().map(|name| (name.to_string(), None));
        secrets.chain(self.env.clone())
    }

    /// Runs where no project is, for some look at the folder they start in.
    pub fn spec(&self, app: &App) -> Spec {
        Spec {
            program: self.program.clone(),
            args: self.args.clone(),
            env: self.env().collect(),
            cwd: app.dir.to_string_lossy().into_owned(),
            ..Spec::default()
        }
    }

    /// Everything it says, once it is done. `name` is that of the agent.
    pub async fn hear(&self, app: &App, name: &str, limit: Duration) -> Result<String> {
        let mut command = Command::new(&self.program);
        command.args(&self.args).current_dir(&app.dir);
        for (name, value) in self.env() {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let said = capture(command, &[], limit, LARGEST, || {}).await?;
        let [output, errors] = [said.stdout, said.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        match said.status {
            Some(status) if status.success() => Ok(format!("{output}\n{errors}")),
            Some(status) => Err(failed(&self.label, status.code(), &output, &errors)),
            None => Err(late(&self.label, name, limit)),
        }
    }
}

pub fn late(label: &str, name: &str, limit: Duration) -> Error {
    Error::Refused(format!("{name} did not answer `{label}` within {} s", limit.as_secs()))
}

pub fn failed(label: &str, code: Option<i32>, output: &str, errors: &str) -> Error {
    let code = code.map_or("a signal".into(), |code| code.to_string());
    let why = words::why(output, errors).map_or(String::new(), |why| format!(": {why}"));
    Error::Refused(format!("`{label}` exited with {code}{why}"))
}

/// The version an agent says it is now. The file may be another one than when it was last asked.
pub async fn version(app: &'static App, id: &str) -> Result<String> {
    spawn_blocking(move || reload(app)).await??;
    let mut last = None;
    loop {
        let provider = app.providers.get(id)?;
        // One that is of the wrong major version makes room for the next.
        let Some((program, args)) = provider.asks().filter(|(program, _)| last.as_ref() != Some(program)) else {
            refuse!("{} is not on this machine any more", provider.name)
        };
        let mut call = Call::own(&provider, &program, &find::version_args(args));
        call.program = behind(&call.program);
        let said = call.hear(app, &provider.name, PATIENCE).await?;
        let version = version_in(&said);
        remember(app, vec![find::said(&program, version.clone())]).await?;
        let Some(version) = version else { refuse!("{} printed no version", provider.name) };
        if app.providers.get(id)?.found.program.as_ref() == Some(&program) {
            return Ok(version);
        }
        last = Some(program);
    }
}

/// The program of an agent no longer starts.
pub async fn forget(app: &'static App, id: &str) -> Result<()> {
    match app.providers.get(id)?.asks() {
        Some((program, _)) => remember(app, vec![find::said(&program, None)]).await,
        None => Ok(()),
    }
}

/// The last release of an agent, `None` when nothing tells. What its publisher said `since` then is new
/// enough.
pub async fn latest(app: &'static App, provider: &Provider, since: Instant) -> Result<Option<String>> {
    if provider.managed().is_some() {
        return Ok(installs::fresh(app, provider, since.elapsed()).await.map(|install| install.version));
    }
    let (program, update) = (provider.installed()?, &provider.profile.update);
    let shown = unwrapped(program.shown());
    // Its own releases can be a few days behind those of the publisher.
    if let Some(package) = spawn_blocking(move || apt::Package::of(&shown)).await? {
        let _alone = package.alone(app).await;
        return package.latest(app, &provider.name, since).await.map(Some);
    }
    if let Some(package) = &update.latest_npm {
        return npm::latest(package).await.map(Some);
    }
    if update.latest_args.is_empty() {
        return Ok(None);
    }
    let said = Call::own(provider, program, &update.latest_args).hear(app, &provider.name, PATIENCE).await?;
    let about = said.find('{').zip(said.rfind('}')).and_then(|(start, end)| said.get(start..=end));
    let about: Option<Value> = about.and_then(|about| serde_json::from_str(about).ok());
    match about.as_ref().and_then(|about| about["latestVersion"].as_str()) {
        Some(version) => Ok(Some(version.into())),
        None => refuse!("{} named no latestVersion when asked for updates", provider.name),
    }
}
