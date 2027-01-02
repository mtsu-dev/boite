//! The brain: one folder of rules and skills that a person shares with all their agents.
//!
//! Each new session is told its instructions and which skills there are ([`folder`]). The profiles of the agents can lead
//! to it as well, for what runs outside Boite ([`links`]), and git keeps it the same on several machines ([`sync`]). An
//! edit counts from the next prompt on: whoever needs the folder asks the system first whether it changed.

mod folder;
mod links;
mod sync;

use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    git, plugins,
    router::{Ctx, Routes},
    store::{Db, Tx},
    threads,
};
use agents::Protocol;
use api::{
    ThreadId, Time,
    brain::{self, Commands, Config, Configure, Get, LinkSkills, LinkSkillsParams, Status, Sync},
    git::GitStatus,
    threads::{Command, Thread},
};
use folder::Folder;
pub use folder::INSTRUCTIONS;
use host::task::spawn_blocking;
use links::Failure;
pub use links::Ours;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
pub use sync::due;

pub const KEPT: &str = "brain";
const KNOWN: &str = "brain-state";
/// The longest pause between two pulls: a day, in minutes.
const RAREST: u32 = 24 * 60;

#[derive(Default)]
pub struct Brain {
    /// One change at a time of the folder and of what leads to it.
    alone: tokio::sync::Mutex<()>,
    /// As it was read last.
    folder: Mutex<Option<Arc<Folder>>>,
}

/// What Boite did with the folder.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    last_sync: Option<Time>,
    /// Why the last pull that nobody asked for failed.
    pull_error: Option<String>,
    links: Vec<Ours>,
    /// By the path of what should have been one.
    failed: BTreeMap<String, Failure>,
}

/// The links that the Boite before this one made are links of this one, which gives back what they replaced.
pub fn take_over(tx: &mut Tx, links: Vec<Ours>, last_sync: Option<Time>, pull_error: Option<String>) -> Result<()> {
    tx.put_document(KNOWN, &Known { last_sync, pull_error, links, failed: BTreeMap::new() })
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Commands, _>(|ctx, _| async move { spawn_blocking(move || menu(ctx.app)).await? });
    routes.call::<Get, _>(|ctx, _| status(ctx.app));
    routes.call::<Configure, _>(configure);
    routes.call::<Sync, _>(|ctx, _| async move {
        sync::run(ctx.app, true).await?;
        status(ctx.app).await
    });
    routes.call::<LinkSkills, _>(|ctx, LinkSkillsParams { harness }| async move {
        let _alone = ctx.app.brain.alone.lock().await;
        spawn_blocking(move || {
            let Some(folder) = folder(ctx.app)? else {
                refuse!("brain.linkSkills: connect a brain folder first; its skills are what gets linked")
            };
            links::give_skills(ctx.app, &folder, harness)
        })
        .await??;
        status(ctx.app).await
    });
}

/// Repairs the links that went while no core ran, and pulls what is new if the person wants that.
pub fn start(app: &'static App) -> Result<()> {
    let config = app.read(|view| config(view))?;
    host::task::spawn(async move {
        let alone = app.brain.alone.lock().await;
        let linked = relink(app).await;
        drop(alone);
        if let Err(error) = linked {
            log!("brain: its links are not repaired: {}", error.problem().message);
        }
        if config.path.is_some() && config.auto_pull.is_some_and(|pull| pull.on_startup) {
            sync::pull(app).await;
        }
    });
    Ok(())
}

fn config(db: &Db) -> Result<Config> {
    db.document(KEPT)
}

/// Whether an agent is told what Boite is.
pub fn guides(db: &Db) -> Result<bool> {
    Ok(config(db)?.boite_guide != Some(false))
}

impl Brain {
    /// The folder as it is now. A prompt asks this while nobody else can write, so all that has not changed is known.
    fn read(&self, path: &str) -> Result<Arc<Folder>> {
        let mut known = self.folder.lock();
        if let Some(folder) = known.as_ref().filter(|folder| folder.root == Path::new(path) && folder.is_current()) {
            return Ok(folder.clone());
        }
        // One that cannot be read any more is not kept in its old state.
        *known = None;
        Ok(known.insert(Folder::read(path)?.into()).clone())
    }
}

/// The folder as it is now, if one is connected.
fn folder(app: &'static App) -> Result<Option<Arc<Folder>>> {
    app.read(|view| config(view))?.path.map(|path| app.brain.read(&path)).transpose()
}

/// What the agent of a conversation is told of the folder.
pub fn instructions(app: &App, db: &Db, thread: &Thread) -> Result<String> {
    let Config { path: Some(path), enabled: true, .. } = config(db)? else { return Ok(String::new()) };
    app.brain.read(&path)?.told(&thread.provider_id, &listed(app, db, thread)?)
}

/// The same in the words of the Boite before this one, whose hash says what it told a session.
pub fn former(told: &str) -> String {
    let ours = "The instructions below apply to every turn of this session.";
    let its = "Instructions below apply to every turn of this session and come again only when they change.";
    told.trim_start_matches('\n').replacen(ours, its, 1) + "\n"
}

/// The skills that Claude Code lists to its model by itself, unless its conversation has no tool for them.
fn listed(app: &App, db: &Db, thread: &Thread) -> Result<HashSet<PathBuf>> {
    let tools = thread.context_mode.as_ref().and_then(|context| context.tools.as_ref());
    let is_blind = tools.is_some_and(|tools| !tools.iter().any(|tool| tool == "Skill"));
    if is_blind || app.providers.get(&thread.provider_id)?.protocol != Some(Protocol::Claude) {
        return Ok(HashSet::new());
    }
    let home = accounts::home(app, &db.get(thread.account_id)?)?;
    let own = [home.join("skills"), Path::new(&thread.cwd).join(".claude/skills")];
    let skills = own.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
    Ok(skills.filter_map(|skill| host::real(skill.path().join("SKILL.md")).ok()).collect())
}

/// What the composer offers beside the commands of the agent: the skills of the folder, then what plugins bring.
fn menu(app: &'static App) -> Result<Vec<Command>> {
    let mut all = commands(app)?;
    for own in app.read(|view| plugins::slash_commands(app, view))? {
        if !all.iter().any(|command| command.name == own.name) {
            all.push(own);
        }
    }
    Ok(all)
}

/// The skills that a person calls, which need no more than a folder. One that cannot be read has none.
fn commands(app: &'static App) -> Result<Vec<Command>> {
    let Ok(Some(folder)) = folder(app) else { return Ok(vec![]) };
    let mut seen = HashSet::new();
    let called = folder.called().filter(|(entry, _)| seen.insert(entry.name.clone()));
    let command = |entry: &brain::Entry| Command {
        name: entry.name.clone(),
        description: Some(entry.description.clone()),
        hint: None,
    };
    Ok(called.map(|(entry, _)| command(entry)).collect())
}

/// Puts what a skill says in the place of the `/name` that calls it, unless the agent has a command of that name.
pub fn expand(app: &App, db: &Db, thread: ThreadId, prompt: String) -> Result<String> {
    let Some(called) = prompt.strip_prefix('/') else { return Ok(prompt) };
    let name = called.split(char::is_whitespace).next().unwrap_or_default();
    let own = threads::commands(db, thread)?;
    let Some(path) = config(db)?.path.filter(|_| !own.iter().any(|command| command.name == name)) else {
        return Ok(prompt);
    };
    let Ok(folder) = app.brain.read(&path) else { return Ok(prompt) };
    let skill = folder.called().find(|(entry, body)| entry.name == name && !body.trim().is_empty());
    Ok(skill.map_or_else(|| prompt.clone(), |(_, body)| body.clone() + &called[name.len()..]))
}

async fn configure(ctx: Ctx, wanted: Config) -> Result<Status> {
    // The interface says the first two in its own language: by their beginning, and by the word `absolute`.
    if let Some(path) = &wanted.path {
        if !Path::new(path).is_absolute() {
            return Err(Error::Invalid("brain.path must be an absolute folder path or null".into()));
        }
        if fs::read_dir(path).is_err() {
            return Err(Error::Invalid(format!("brain.path {path}: expected an existing, readable folder")));
        }
    }
    if wanted.enabled && wanted.path.is_none() {
        let data = json!({ "field": "path", "expected": "a folder when enabled" });
        return Err(Error::Wrong("brain.path is required when enabled".into(), data));
    }
    if wanted.auto_pull.is_some_and(|pull| pull.interval_minutes > RAREST) {
        return Err(Error::Invalid(format!("brain.autoPull.intervalMinutes: expected 0 to {RAREST}, 0 for never")));
    }
    let alone = ctx.app.brain.alone.lock().await;
    ctx.app.write(|tx| {
        let before = config(tx)?;
        let config = Config {
            auto_pull: wanted.auto_pull.or(before.auto_pull),
            global_instructions: wanted.global_instructions.or(before.global_instructions),
            boite_guide: wanted.boite_guide.or(before.boite_guide),
            ..wanted
        };
        if config.path != before.path {
            let known: Known = tx.document(KNOWN)?;
            tx.put_document(KNOWN, &Known { last_sync: None, pull_error: None, ..known })?;
        }
        tx.put_document(KEPT, &config)?;
        sync::schedule(tx, &config)?;
        tx.emit(&config);
        Ok(())
    })?;
    relink(ctx.app).await?;
    drop(alone);
    status(ctx.app).await
}

/// Whether the folder is for whatever runs on this machine, not only for the agents of Boite.
fn is_global(config: &Config) -> bool {
    config.enabled && config.global_instructions == Some(true)
}

/// Has the profiles lead to the folder, or not any more.
async fn relink(app: &'static App) -> Result<()> {
    spawn_blocking(move || {
        let config = app.read(|view| config(view))?;
        let is_global = is_global(&config);
        let folder = config.path.filter(|_| is_global).map(|path| app.brain.read(&path)).transpose()?;
        links::apply(app, folder.as_deref())
    })
    .await?
}

async fn status(app: &'static App) -> Result<Status> {
    let mut status = spawn_blocking(move || look(app)).await??;
    if let Some(path) = status.config.path.as_ref().map(PathBuf::from).filter(|path| path.join(".git").exists()) {
        match git::look(&path).await {
            Ok(git) => {
                let dirty = !git.changes.is_empty();
                let GitStatus { branch, upstream, ahead, behind, .. } = git;
                status.git = Some(brain::Git { branch, upstream, ahead, behind, dirty });
            }
            Err(error) => status.problems.push(error.problem().message),
        }
    }
    Ok(status)
}

fn look(app: &'static App) -> Result<Status> {
    let (config, known) = app.read(|view| Ok((config(view)?, view.document::<Known>(KNOWN)?)))?;
    let mut status = Status { last_sync: known.last_sync, ..Status::default() };
    let folder = config.path.as_ref().map(|path| app.brain.read(path)).transpose();
    let folder = folder.unwrap_or_else(|error| {
        status.problems.push(error.problem().message);
        None
    });
    status.links = links::all(folder.as_deref().filter(|_| is_global(&config)), &known);
    if let Some(folder) = folder {
        status.skills = Some(links::coverage(&folder, &known));
        // What would end every turn is said here first.
        let told = ["claude", "antigravity"].map(|agent| folder.told(agent, &HashSet::new()));
        status.problems = folder.problems.clone();
        let wrong = told.into_iter().find_map(Result::err).filter(|_| config.enabled);
        status.problems.extend(wrong.map(|error| error.problem().message));
        status.entries = folder.all.iter().map(|(entry, _)| entry.clone()).collect();
    }
    status.problems.extend(known.pull_error);
    Ok(Status { config, ..status })
}
