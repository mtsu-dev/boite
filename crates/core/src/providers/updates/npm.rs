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
    env, fs, io,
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
        let (prefix, folder) = (prefix.to_path_buf(), packages.join(&name));
        let mut package = Self { name, version: None, prefix, folder, commands, aside: vec![] };
        // Only what npm itself puts beside its packages proves that they are its own.
        let is_npm =
            is_below || package.names().iter().any(|name| package.commands.join(format!("{name}.cmd")).exists());
        package.version = package.about()["version"].as_str().map(String::from);
        package.aside = package.aside();
        is_npm.then_some(package)
    }

    fn about(&self) -> Value {
        let about = fs::read(self.folder.join("package.json")).ok();
        about.and_then(|about| serde_json::from_slice(&about).ok()).unwrap_or_default()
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
        let wanted = format!("{}@{version}", self.name);
        Call {
            program: npm.to_string_lossy().into_owned(),
            // Newer ones run the scripts of a package only if they are told to, and some agents need theirs.
            args: vec!["install".into(), "-g".into(), format!("--allow-scripts={}", self.name), wanted.clone()],
            env: self.env(),
            label: format!("npm install -g {wanted}"),
        }
    }

    fn aside(&self) -> Vec<(PathBuf, PathBuf)> {
        let commands =
            self.names().into_iter().flat_map(|name| Self::shims(&name)).map(|shim| self.commands.join(shim));
        let all = [self.folder.clone()].into_iter().chain(commands).map(|path| {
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
        for (path, aside) in &left {
            remove(path)?;
            fs::rename(aside, path)?;
        }
        Ok(!left.is_empty())
    }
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
        let program = host::real(program).unwrap().to_string_lossy().into_owned();
        let package = Package::of(&program).unwrap();
        assert_eq!((&*package.name, package.version.as_deref()), ("@some/agent", Some("1.2.0")));
        assert!(package.has(&program) && !package.has("/bin/sh"));
        assert!(!package.put_back().unwrap());

        // It was cut between the two: the old one is aside, and half of the new one in its place.
        let (folder, aside) = package.aside[0].clone();
        fs::rename(&folder, aside).unwrap();
        fs::create_dir(&folder).unwrap();
        assert!(package.put_back().unwrap());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        fs::remove_dir_all(made).unwrap();
    }

    #[test]
    fn npm_names_what_it_moves_aside_by_its_path() {
        let folder = PathBuf::from("/opt/npm/lib/node_modules/opencode-ai");
        let (name, version) = ("opencode-ai".into(), None);
        let (prefix, commands) = ("/opt/npm".into(), "/opt/npm/bin".into());
        let package = Package { name, version, prefix, folder, commands, aside: vec![] };
        // As `retirePath` of npm says it.
        assert_eq!(package.aside()[0].1, Path::new("/opt/npm/lib/node_modules/.opencode-ai-VmuMw6zS"));
    }
}
