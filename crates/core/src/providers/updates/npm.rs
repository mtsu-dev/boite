//! Agents that npm installed for every project of this machine.

use super::read::{Call, PATIENCE};
use crate::{
    error::{Result, refuse},
    providers::{find::real, installs::remove},
    web,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use hyper::Request;
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs, io, iter,
    path::{Path, PathBuf},
};
use tokio::time::timeout;

/// A package, and where npm keeps it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    /// The version it had when it was found, as it says itself.
    pub version: Option<String>,
    /// What npm was told to install under.
    prefix: PathBuf,
    folder: PathBuf,
    /// Where the commands of its packages are.
    commands: PathBuf,
    /// The packages beside it that run its hooks, which work with its very version alone, and the version of each.
    #[serde(default)]
    hooks: Vec<(String, Option<String>)>,
    /// How much there was in the folder of each, the package first.
    #[serde(default)]
    held: Vec<usize>,
    /// What npm moves aside while it installs, and to where: the package, and its commands.
    aside: Vec<(PathBuf, PathBuf)>,
}

/// The last version of a package.
pub async fn latest(name: &str) -> Result<String> {
    let address = format!("https://registry.npmjs.org/{}/latest", name.replace('/', "%2F"));
    let request = Request::get(address).header("accept", "application/json").body(vec![]);
    let answer =
        timeout(PATIENCE, web::send(request.map_err(anyhow::Error::from)?)).await.map_err(anyhow::Error::from)??;
    if !answer.status().is_success() {
        refuse!("the npm registry answered {} for {name}", answer.status().as_str());
    }
    let about: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
    match about["version"].as_str() {
        Some(version) => Ok(version.into()),
        None => refuse!("the npm registry named no version for {name}"),
    }
}

impl Package {
    /// The package a program is part of. Those of pnpm and Bun look alike, and are theirs to update.
    pub fn of(program: &str) -> Option<Self> {
        let real = real(program);
        // A package can hold others.
        let outermost = |end: &str| real.ancestors().filter(|folder| folder.ends_with(end)).last();
        let below = outermost("lib/node_modules").map(|packages| (packages, packages.parent().and_then(Path::parent)));
        let is_below = below.is_some();
        let (packages, prefix) = match below {
            Some(below) => below,
            None => outermost("node_modules").map(|packages| (packages, packages.parent()))?,
        };
        let prefix = prefix?;
        let mut inside = real.strip_prefix(packages).ok()?.components().map(|part| part.as_os_str().to_string_lossy());
        let first = inside.next()?;
        let name = if first.starts_with('@') { format!("{first}/{}", inside.next()?) } else { first.into_owned() };
        let commands = if is_below { prefix.join("bin") } else { prefix.to_path_buf() };
        // Part by part: npm names what it moves aside by this path, which has one kind of slash.
        let folder = name.split('/').fold(packages.to_path_buf(), |folder, part| folder.join(part));
        let prefix = prefix.to_path_buf();
        let (version, hooks, held, aside) = (None, vec![], vec![], vec![]);
        let mut package = Self { name, version, prefix, folder, commands, hooks, held, aside };
        // Only what npm itself puts beside its packages proves that they are its own.
        let is_npm =
            is_below || package.names().iter().any(|name| package.commands.join(format!("{name}.cmd")).exists());
        package.version = version_in(&package.folder);
        package.hooks = package.hooks();
        package.held = package.folders().map(|(folder, _)| held_in(&folder)).collect();
        package.aside = package.aside();
        is_npm.then_some(package)
    }

    fn about(&self) -> Value {
        let about = fs::read(self.folder.join("package.json")).ok();
        about.and_then(|about| serde_json::from_slice(&about).ok()).unwrap_or_default()
    }

    /// The packages of its hooks, which have its publisher and its name. One that somebody linked there is theirs.
    fn hooks(&self) -> Vec<(String, Option<String>)> {
        let Some((_, name)) = self.name.split_once('/') else { return vec![] };
        let begins = format!("{name}-hooks-");
        let beside = self.folder.parent().and_then(|packages| fs::read_dir(packages).ok());
        let found = beside.into_iter().flatten().flatten();
        let found = found.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).filter_map(|entry| {
            let name = entry.file_name().into_string().ok().filter(|name| name.starts_with(&begins))?;
            Some((name, version_in(&entry.path())))
        });
        let mut found: Vec<_> = found.collect();
        found.sort();
        found
    }

    /// Its folder and those of its hooks, with the version that was in each.
    fn folders(&self) -> impl Iterator<Item = (PathBuf, &Option<String>)> {
        let hooks = self.hooks.iter().map(|(name, version)| (self.folder.with_file_name(name), version));
        iter::once((self.folder.clone(), &self.version)).chain(hooks)
    }

    /// The commands it has.
    fn names(&self) -> Vec<String> {
        match &self.about()["bin"] {
            Value::Object(all) => all.keys().cloned().collect(),
            Value::String(_) => self.name.rsplit('/').next().map(String::from).into_iter().collect(),
            _ => vec![],
        }
    }

    /// The names a command has beside others: of npm, of a console and of PowerShell on Windows.
    fn shims(name: &str) -> [String; 3] {
        [name.into(), format!("{name}.cmd"), format!("{name}.ps1")]
    }

    /// Has npm install into the prefix of this very copy.
    pub fn env(&self) -> Vec<(String, Option<String>)> {
        // It is taken in either case.
        let other = ("NPM_CONFIG_PREFIX".to_string(), None);
        vec![other, ("npm_config_prefix".into(), Some(self.prefix.to_string_lossy().into_owned()))]
    }

    /// Whether a program is one of its files, or what npm made to start one.
    pub fn has(&self, program: &str) -> bool {
        let program = real(program);
        let is_shim = || {
            let name = program.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            self.names().iter().flat_map(|name| Self::shims(name)).any(|shim| shim.to_lowercase() == name)
        };
        program.starts_with(&self.folder) || program.parent() == Some(&*self.commands) && is_shim()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Refuses what npm could not replace, before it tries for nothing.
    pub fn check_place(&self, name: &str) -> Result<()> {
        let around = self.folder.parent().into_iter().chain(self.commands.exists().then_some(&*self.commands));
        let Some(closed) = around.into_iter().find(|folder| !host::can_write(folder)) else { return Ok(()) };
        let (prefix, closed, user) = (self.prefix.to_string_lossy(), closed.to_string_lossy(), user());
        refuse!(
            { "says": "update-prefix", "name": name, "prefix": prefix, "user": user, "closed": closed },
            "{name} is installed under {prefix}, and {user} cannot write {closed}, so its updater cannot replace it. \
             Install it under an npm prefix {user} owns and put that prefix's bin directory first on the core's PATH."
        )
    }

    /// `npm` is its program.
    pub fn install(&self, npm: &Path, version: &str) -> Call {
        let scope = self.name.split('/').next().unwrap_or_default();
        let hooks = self.hooks.iter().map(|(name, _)| format!("{scope}/{name}@{version}"));
        let wanted: Vec<_> = iter::once(format!("{}@{version}", self.name)).chain(hooks).collect();
        let label = format!("npm install -g {}", wanted.join(" "));
        // Newer ones run the scripts of a package only if they are told to, and some agents need theirs.
        let args = ["install".into(), "-g".into(), format!("--allow-scripts={}", self.name)];
        let args = args.into_iter().chain(wanted).collect();
        Call { program: npm.to_string_lossy().into_owned(), args, env: self.env(), label }
    }

    fn aside(&self) -> Vec<(PathBuf, PathBuf)> {
        let commands =
            self.names().into_iter().flat_map(|name| Self::shims(&name)).map(|shim| self.commands.join(shim));
        let all = self.folders().map(|(folder, _)| folder).chain(commands).map(|path| {
            let hash = BASE64_STANDARD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, path.to_string_lossy().as_bytes()));
            let hash: String = hash.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let aside = path.with_file_name(format!(".{name}-{hash}"));
            (path, aside)
        });
        // What is there already is of an older npm, and nobody's business.
        all.filter(|(_, aside)| !is_there(aside)).collect()
    }

    /// Puts back what an npm that was cut short had moved aside, as npm itself does after an error. Says whether there
    /// was something.
    pub fn put_back(&self) -> io::Result<bool> {
        let left: Vec<_> = self.aside.iter().filter(|(_, aside)| is_there(aside)).collect();
        // It clears the old ones away once the new ones are whole, a file at a time. All of the new ones stay then: they
        // go together.
        let held = self.held.iter().copied().chain(iter::repeat(1));
        let is_whole = self.folders().zip(held).any(|((folder, before), held)| {
            let aside = self.aside.iter().find(|(path, _)| *path == folder);
            aside.is_some_and(|(_, aside)| held_in(aside) < held)
                && version_in(&folder).is_some_and(|now| Some(&now) != before.as_ref())
        });
        for (path, aside) in &left {
            if is_whole {
                remove(aside)?;
            } else {
                remove(path)?;
                fs::rename(aside, path)?;
            }
        }
        Ok(!is_whole && !left.is_empty())
    }
}

/// How many files and folders are in it.
fn held_in(folder: &Path) -> usize {
    fs::read_dir(folder).map_or(0, |all| all.count())
}

fn version_in(folder: &Path) -> Option<String> {
    let about: Value = serde_json::from_slice(&fs::read(folder.join("package.json")).ok()?).ok()?;
    about["version"].as_str().map(String::from)
}

/// Whom a core runs as, for a refusal that is about what they may write.
pub fn user() -> String {
    let named = ["USER", "LOGNAME", "USERNAME"].into_iter().find_map(|name| env::var(name).ok());
    named.unwrap_or_else(|| "the core's user".into())
}

fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_npm_moved_aside_comes_back() {
        let made = env::temp_dir().join(format!("boite-npm-{}", std::process::id()));
        let program = made.join("lib/node_modules/@some/agent/bin/it");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "old").unwrap();
        let about = r#"{"name":"@some/agent","version":"1.2.0","bin":{"some":"bin/it"}}"#;
        fs::write(made.join("lib/node_modules/@some/agent/package.json"), about).unwrap();
        let beside = made.join("lib/node_modules/@some");
        let has = |name: &str, version: &str| {
            fs::create_dir_all(beside.join(name)).unwrap();
            fs::write(beside.join(name).join("package.json"), format!(r#"{{"version":"{version}"}}"#)).unwrap();
        };
        has("agent-hooks-ours", "1.2.0");
        has("agent-hooks-stale", "1.1.0");
        has("agents", "1.2.0");
        #[cfg(unix)]
        std::os::unix::fs::symlink(beside.join("agents"), beside.join("agent-hooks-linked")).unwrap();
        let program = host::real(program).unwrap().to_string_lossy().into_owned();
        let package = Package::of(&program).unwrap();
        assert_eq!((&*package.name, package.version.as_deref()), ("@some/agent", Some("1.2.0")));
        assert_eq!(package.folder.as_os_str(), host::real(beside.join("agent")).unwrap().as_os_str());
        assert!(package.has(&program) && !package.has("/bin/sh"));
        assert!(!package.put_back().unwrap());
        // Its hooks go to its new version with it, and one that an update left behind too.
        let call = package.install(Path::new("npm"), "1.3.0");
        let wanted = ["@some/agent@1.3.0", "@some/agent-hooks-ours@1.3.0", "@some/agent-hooks-stale@1.3.0"];
        assert_eq!(call.args[3..], wanted);

        // It was cut between the two: the old ones are aside, and half of a new one in its place.
        let moved = &package.aside[..3];
        let move_aside = || moved.iter().for_each(|(folder, aside)| fs::rename(folder, aside).unwrap());
        let versions = || ["agent", "agent-hooks-ours", "agent-hooks-stale"].map(|name| version_in(&beside.join(name)));
        let before = versions();
        move_aside();
        fs::create_dir(&moved[0].0).unwrap();
        assert!(package.put_back().unwrap());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        assert_eq!(versions(), before);

        // It was cut while it cleared the old ones away, in the middle of the first or after it: the new ones are whole,
        // and none of the old ones goes back.
        let packages = ["agent", "agent-hooks-ours", "agent-hooks-stale"];
        for (gone, version) in [(moved[0].1.join("bin"), "1.3.0"), (moved[0].1.clone(), "1.4.0")] {
            let package = Package::of(&program).unwrap();
            move_aside();
            packages.into_iter().for_each(|name| has(name, version));
            fs::remove_dir_all(gone).unwrap();
            assert!(!package.put_back().unwrap(), "{version}");
            assert_eq!(versions(), [(); 3].map(|()| Some(version.into())));
            assert!(!moved.iter().any(|(_, aside)| is_there(aside)), "nothing is in the way of the next one");
            fs::create_dir(beside.join("agent/bin")).unwrap();
            fs::write(&program, "new").unwrap();
        }
        fs::remove_dir_all(made).unwrap();
    }

    #[test]
    fn npm_names_what_it_moves_aside_by_its_path() {
        let folder = PathBuf::from("/opt/npm/lib/node_modules/opencode-ai");
        let (name, version) = ("opencode-ai".into(), None);
        let (prefix, commands) = ("/opt/npm".into(), "/opt/npm/bin".into());
        let (hooks, held, aside) = (vec![], vec![], vec![]);
        let package = Package { name, version, prefix, folder, commands, hooks, held, aside };
        // As `retirePath` of npm says it.
        assert_eq!(package.aside()[0].1, Path::new("/opt/npm/lib/node_modules/.opencode-ai-VmuMw6zS"));
    }
}
