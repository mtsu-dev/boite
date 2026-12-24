//! The links that lead to the folder from the profiles of the agents, for what a person runs outside Boite: its
//! `AGENTS.md` where an agent reads its global instructions, and its skills where it lists its own.
//!
//! These profiles are the person's. A file that a link replaces waits beside it and comes back with the end of the link,
//! and what somebody else put there since is never touched.

use super::{
    KNOWN, Known,
    folder::{AGENTS, Folder},
};
use crate::{
    App,
    accounts::share::usual,
    error::{Result, refuse},
    token,
};
use anyhow::{Context, bail, ensure};
use api::brain::{Coverage, Entry, Harness, Link, LinkState, Remedy};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where an agent keeps what is for every project.
struct Profile {
    name: &'static str,
    /// The variable that moves it, and the folder in there.
    place: (&'static str, &'static str),
    /// Its global instructions, and the file it reads in their place when there is one.
    file: &'static str,
    before: Option<&'static str>,
    /// The program that lists the skills of its `skills` folder by itself.
    skills: Option<(Harness, &'static str)>,
}

const fn profile(
    name: &'static str,
    place: (&'static str, &'static str),
    file: &'static str,
    skills: Option<(Harness, &'static str)>,
) -> Profile {
    Profile { name, place, file, before: None, skills }
}

const OVERRIDE: Option<&str> = Some("AGENTS.override.md");
const PROFILES: [Profile; 8] = [
    profile("Claude Code", ("CLAUDE_CONFIG_DIR", ""), "CLAUDE.md", Some((Harness::Claude, "claude"))),
    Profile { before: OVERRIDE, ..profile("Codex", ("CODEX_HOME", ""), AGENTS, Some((Harness::Codex, "codex"))) },
    profile("OpenCode", ("XDG_CONFIG_HOME", "opencode"), AGENTS, Some((Harness::Opencode, "opencode"))),
    Profile { before: OVERRIDE, ..profile("pi", ("PI_CODING_AGENT_DIR", ""), AGENTS, Some((Harness::Pi, "pi"))) },
    profile("Grok", ("GROK_HOME", ""), AGENTS, Some((Harness::Grok, "grok"))),
    profile("Gemini / Antigravity", ("GEMINI_HOME", ""), "GEMINI.md", None),
    profile("Muse", ("XDG_CONFIG_HOME", "muse"), AGENTS, None),
    profile("Mistral Vibe", ("VIBE_HOME", ""), AGENTS, None),
];

impl Profile {
    fn folder(&self) -> PathBuf {
        let (variable, inside) = self.place;
        // The person reads it, and Windows writes only one kind of slash.
        usual(variable).unwrap_or_default().join(inside).components().collect()
    }

    /// Whether the person has this agent.
    fn is_here(&self) -> bool {
        self.folder().exists() || self.skills.is_some_and(|(_, program)| host::locate(program).is_some())
    }

    /// Refuses one whose agent would not read the link.
    fn check(&self) -> anyhow::Result<()> {
        ensure!(self.folder().is_absolute(), "the folder of this agent has to be an absolute path");
        let before = self.before.map(|file| self.folder().join(file)).filter(|file| is_there(file));
        before.map_or(Ok(()), |file| {
            bail!("{} takes precedence; move it to use the brain globally", file.display());
        })
    }
}

/// A link that Boite made, and what it replaced.
#[derive(Clone, Serialize, Deserialize)]
pub struct Ours {
    path: PathBuf,
    source: PathBuf,
    backup: Option<PathBuf>,
}

/// Why a link could not be made or taken back.
#[derive(Serialize, Deserialize)]
pub struct Failure {
    why: String,
    remedy: Option<Remedy>,
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        // What Windows says when it lets nobody but an administrator make a link.
        let is_locked = error.downcast_ref::<io::Error>().is_some_and(|it| it.kind() == io::ErrorKind::Unsupported);
        Self { why: format!("{error:#}"), remedy: is_locked.then_some(Remedy::WindowsDeveloperMode) }
    }
}

/// Leads every agent to the instructions of a folder, or to none, and gives back what older links replaced.
pub fn apply(app: &'static App, folder: Option<&Folder>) -> Result<()> {
    let mut known: Known = app.read(|view| view.document(KNOWN))?;
    let source = folder.map(|folder| folder.root.join(AGENTS));
    let profiles = if source.is_some() { &PROFILES[..] } else { &[] };
    known.failed.clear();
    for link in known.links.clone() {
        let is_wanted = profiles.iter().any(|profile| profile.folder().join(profile.file) == link.path);
        if is_wanted && source.as_ref() == Some(&link.source) {
            continue;
        }
        match link.undo() {
            Ok(()) => known.links.retain(|other| other.path != link.path),
            Err(error) => known.fail(&link.path, error),
        }
        keep(app, &known)?;
    }
    if let Some(source) = source.filter(|_| folder.is_some_and(|folder| check(folder).is_ok())) {
        for profile in profiles {
            let file = profile.folder().join(profile.file);
            if let Err(error) = profile.check().and_then(|()| lead(app, &mut known, &file, &source)) {
                known.fail(&file, error);
            }
        }
    }
    keep(app, &known)
}

fn keep(app: &'static App, known: &Known) -> Result<()> {
    app.write(|tx| tx.put_document(KNOWN, known))
}

impl Known {
    fn fail(&mut self, path: &Path, error: anyhow::Error) {
        self.failed.insert(shown(path), error.into());
    }
}

fn lead(app: &'static App, known: &mut Known, file: &Path, source: &Path) -> anyhow::Result<()> {
    if leads_to(file, source) || file == source {
        return Ok(());
    }
    if let Some(ours) = known.links.iter().find(|link| link.path == file) {
        ensure!(!is_there(file), "{}", ours.changed());
        fs::create_dir_all(file.parent().unwrap_or(file))?;
        return Ok(host::link_file(source, file)?);
    }
    ensure!(!file.is_dir(), "expected a file; the folder stays as it is");
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let backup = format!("{}.boite-backup-{}", shown(file), token::id::<12>(""));
    let backup = is_there(file).then(|| PathBuf::from(backup));
    // Before the file moves: a core that stops right after it still knows where it is.
    known.links.push(Ours { path: file.into(), source: source.into(), backup: backup.clone() });
    keep(app, known).map_err(|error| error.into_anyhow())?;
    let made = backup.as_ref().map_or(Ok(()), |backup| fs::rename(file, backup)).and_then(|()| {
        host::link_file(source, file).inspect_err(|_| {
            // Somebody else may have put another file there meanwhile. That one stays, and this one waits.
            backup.as_ref().filter(|_| !is_there(file)).map(|backup| fs::rename(backup, file));
        })
    });
    if made.is_err() && !backup.is_some_and(|backup| is_there(&backup)) {
        known.links.pop();
    }
    Ok(made?)
}

impl Ours {
    fn undo(&self) -> anyhow::Result<()> {
        if is_there(&self.path) {
            ensure!(leads_to(&self.path, &self.source), "{}", self.changed());
            fs::remove_file(&self.path)?;
        }
        self.backup.as_ref().map_or(Ok(()), |backup| {
            fs::rename(backup, &self.path).with_context(|| format!("the original is {}", backup.display()))
        })
    }

    fn changed(&self) -> String {
        let original = self.backup.as_ref().map(|backup| format!("; the original is {}", backup.display()));
        format!("it changed outside Boite{}", original.unwrap_or_default())
    }
}

fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn leads_to(link: &Path, source: &Path) -> bool {
    let is_same = || Some(host::real(link).ok()? == host::real(source).ok()?);
    fs::read_link(link).is_ok_and(|to| to == source || is_same() == Some(true))
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Whether a folder has instructions that can be for everybody.
fn check(folder: &Folder) -> Result<(), String> {
    match folder.all.iter().find(|(entry, _)| entry.path == AGENTS) {
        Some((Entry { error: Some(error), .. }, _)) => Err(error.clone()),
        Some((_, text)) if !text.is_empty() => Ok(()),
        _ => Err(format!("{}: expected a nonempty {AGENTS} for global instructions", folder.root.display())),
    }
}

/// Where each agent reads its global instructions, when they are to come from a folder, and what is still to be given
/// back.
pub fn all(folder: Option<&Folder>, known: &Known) -> Vec<Link> {
    let blocked = |name: &str, path: &Path, why: String, remedy| {
        let (name, path) = (name.to_string(), shown(path));
        Link { name, path, state: LinkState::Blocked, error: Some(why), remedy }
    };
    let failed = |path: &Path| known.failed.get(&shown(path)).map(|failure| (failure.why.clone(), failure.remedy));
    let mut links = vec![];
    if let Some(folder) = folder {
        let (wrong, source) = (check(folder).err(), folder.root.join(AGENTS));
        for profile in &PROFILES {
            let file = profile.folder().join(profile.file);
            let is_ours = known.links.iter().any(|link| link.path == file && link.source == source);
            links.push(if let Some(wrong) = &wrong {
                blocked(profile.name, &file, wrong.clone(), Some(Remedy::BrainAgentsMd))
            } else if let Err(error) = profile.check() {
                blocked(profile.name, &file, error.to_string(), None)
            } else if let Some((why, remedy)) = failed(&file) {
                blocked(profile.name, &file, why, remedy)
            } else if leads_to(&file, &source) || file == source {
                let state = if is_ours { LinkState::Linked } else { LinkState::Existing };
                Link { name: profile.name.into(), path: shown(&file), state, error: None, remedy: None }
            } else {
                blocked(profile.name, &file, "global instructions are not linked to this brain".into(), None)
            });
        }
    }
    for link in &known.links {
        if !links.iter().any(|shown| Path::new(&shown.path) == link.path) {
            let (why, remedy) = failed(&link.path).unwrap_or_else(|| ("it is still to be given back".into(), None));
            links.push(blocked("Previous profile", &link.path, why, remedy));
        }
    }
    links
}

/// How many of the skills of the folder each agent of this machine finds in its own.
pub fn coverage(folder: &Folder, known: &Known) -> Vec<Coverage> {
    let skills = folder.skills();
    let of = |profile: &Profile| {
        let own = profile.folder().join("skills");
        let missing: Vec<_> = skills.keys().filter(|name| !is_there(&own.join(name))).cloned().collect();
        Some(Coverage {
            harness: profile.skills?.0,
            name: profile.name.into(),
            total: skills.len(),
            present: skills.len() - missing.len(),
            missing,
            error: known.failed.get(&shown(&own)).map(|failure| failure.why.clone()),
            path: shown(&own),
        })
    };
    PROFILES.iter().filter(|profile| profile.is_here()).filter_map(of).collect()
}

/// Gives an agent the skills it lacks. They are its own from then on: nothing takes them back.
pub fn give_skills(app: &'static App, folder: &Folder, harness: Harness) -> Result<()> {
    let is_it = |profile: &&Profile| profile.skills.is_some_and(|(its, _)| its == harness);
    let profile = PROFILES.iter().find(is_it).expect("each has a profile");
    if !profile.is_here() {
        refuse!(
            { "field": "harness" },
            "brain.linkSkills: {} does not exist and {} is not installed on this machine",
            profile.folder().display(),
            profile.name
        );
    }
    let own = profile.folder().join("skills");
    let give = |(name, folder): (String, PathBuf)| {
        let path = own.join(name);
        let made = if is_there(&path) { Ok(()) } else { host::link_folder(&folder, &path) };
        made.err().map(|error| format!("{}: {error}", path.display()))
    };
    let failures: Vec<_> = match fs::create_dir_all(&own) {
        Ok(()) => folder.skills().into_iter().filter_map(give).collect(),
        Err(error) => vec![format!("{}: {error}", own.display())],
    };
    let mut known: Known = app.read(|view| view.document(KNOWN))?;
    known.failed.remove(&shown(&own));
    if !failures.is_empty() {
        known.fail(&own, anyhow::anyhow!(failures.join("; ")));
    }
    keep(app, &known)
}
