//! Where this machine has the program that a provider's file names.

use super::file::{Kind, Place, Profile};
use api::Time;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// What the `{places}` of one provider's file stand for.
pub struct Places(Vec<(&'static str, String)>);

impl Places {
    /// `dir` is the data folder, `program` this very program.
    pub fn new(dir: &Path, program: &Path, id: &str) -> Self {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let known = [
            ("{home}", env::home_dir().map(|home| text(&home))),
            ("{appdata}", env::var("APPDATA").ok()),
            // The release that Boite installed itself.
            ("{agentsDir}", Some(text(&dir.join("agents").join(id).join("current")))),
            ("{shippedDir}", program.parent().map(text)),
            ("{browserNoop}", Some(host::NO_BROWSER.into())),
        ];
        Self(known.into_iter().filter_map(|(place, value)| Some((place, value?))).collect())
    }

    /// The text with its places filled in, or `None` when it names one this machine does not have.
    pub fn fill(&self, text: &str) -> Option<String> {
        let filled = self.0.iter().fold(text.to_string(), |text, (place, value)| text.replace(place, value));
        let unknown = ["{home}", "{appdata}", "{shippedDir}", "{npmRoot}", "{isolationDir}"];
        (!unknown.iter().any(|place| filled.contains(place))).then_some(filled)
    }
}

/// A program to start, with what comes before any other argument: a script, when the program is what reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub path: String,
    pub script: Option<String>,
}

impl Program {
    /// What a person knows it by.
    pub fn shown(&self) -> &str {
        self.script.as_ref().unwrap_or(&self.path)
    }
}

/// The version of a program, as of the date of its file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    date: Time,
    /// `None` when it would not say.
    major: Option<u32>,
}

pub type Versions = BTreeMap<String, Version>;

/// A program whose version nobody asked yet, and the arguments that ask it.
pub type Unsure = (Program, Vec<String>);

pub struct Search<'a> {
    versions: &'a Versions,
    /// Where the package managers of Node keep what they install for every project.
    packages: Vec<PathBuf>,
    pub unsure: Vec<Unsure>,
}

impl<'a> Search<'a> {
    pub fn new(versions: &'a Versions) -> Self {
        Self { versions, packages: packages(), unsure: vec![] }
    }

    /// The first place of a file that leads to a program.
    pub fn find(&mut self, profile: &Profile, places: &Places) -> Option<Program> {
        let detect = &profile.detect;
        if detect.command.as_deref().is_some_and(|name| host::locate(name).is_none())
            || detect.file.as_deref().is_some_and(|file| self.file(file, places).is_none())
        {
            return None;
        }
        for place in &profile.executable {
            let Some(program) = self.look(place, places) else { continue };
            let Some(major) = place.major else { return Some(program) };
            let Some(date) = date(program.shown()) else { continue };
            match self.versions.get(program.shown()).filter(|version| version.date == date) {
                Some(version) if version.major == Some(major) => return Some(program),
                Some(_) => {}
                // The places after it are right only when this one is not.
                None => {
                    self.unsure.push((program, profile.update.version_args.clone()));
                    return None;
                }
            }
        }
        None
    }

    fn look(&self, place: &Place, places: &Places) -> Option<Program> {
        let path = match place.kind {
            Kind::Path => host::locate(&place.value)?,
            Kind::File => self.file(&place.value, places)?,
            Kind::Npm => return self.package(&place.value),
        };
        Some(Program { path: path.to_string_lossy().into_owned(), script: None })
    }

    fn file(&self, value: &str, places: &Places) -> Option<PathBuf> {
        let is_there = |path: &PathBuf| path.is_file();
        let Some(inside) = value.strip_prefix("{npmRoot}/") else {
            return places.fill(value).map(PathBuf::from).filter(is_there);
        };
        self.packages.iter().map(|folder| folder.join(inside)).find(is_there)
    }

    /// `package#program`, as its `package.json` says where the program is.
    fn package(&self, value: &str) -> Option<Program> {
        let (package, name) = value.split_once('#').unwrap_or((value, ""));
        self.packages.iter().find_map(|packages| {
            let folder = packages.join(package);
            let about: Value = serde_json::from_slice(&fs::read(folder.join("package.json")).ok()?).ok()?;
            let script = match &about["bin"] {
                Value::Object(all) => all.get(name).or_else(|| all.values().next())?.as_str()?,
                one => one.as_str()?,
            };
            let script = folder.join(script.trim_start_matches("./"));
            // The Node that the package was installed with, before any other.
            let own = [packages.join("../../bin/node"), packages.join("../node.exe")];
            let node = own.into_iter().find(|node| node.is_file()).or_else(|| host::locate("node"));
            let node = node.or_else(|| host::locate("bun"))?;
            let text = |path: PathBuf| path.to_string_lossy().into_owned();
            script.is_file().then(|| Program { path: text(node), script: Some(text(script)) })
        })
    }
}

/// Every folder of global packages there may be, whatever the system: the ones it does not have are not there.
fn packages() -> Vec<PathBuf> {
    let var = |name| env::var_os(name).map(PathBuf::from);
    let home = env::home_dir().unwrap_or_default();
    let prefix = var("npm_config_prefix").or_else(|| var("NPM_CONFIG_PREFIX"));
    let beside = ["npm", "node"].into_iter().filter_map(|name| {
        let folder = host::locate(name)?.canonicalize().ok()?.parent()?.to_path_buf();
        Some([folder.join("node_modules"), folder.join("../lib/node_modules")])
    });
    let pnpm = [
        var("PNPM_HOME"),
        Some(home.join(".local/share/pnpm")),
        Some(home.join("Library/pnpm")),
        var("LOCALAPPDATA").map(|folder| folder.join("pnpm")),
    ];
    let bun = var("BUN_INSTALL").unwrap_or_else(|| home.join(".bun"));
    let mut all: Vec<PathBuf> =
        prefix.iter().flat_map(|npm| [npm.join("lib/node_modules"), npm.join("node_modules")]).collect();
    all.extend(var("APPDATA").map(|folder| folder.join("npm/node_modules")));
    all.extend(beside.flatten());
    all.extend(pnpm.into_iter().flatten().map(|pnpm| pnpm.join("global/5/node_modules")));
    all.push(bun.join("install/global/node_modules"));
    all.push(home.join(".npm-global/lib/node_modules"));
    all.extend(["/usr/local", "/opt/homebrew", "/usr"].map(|prefix| Path::new(prefix).join("lib/node_modules")));
    all.retain(|folder| folder.is_dir());
    all
}

fn date(path: &str) -> Option<Time> {
    let since = fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Time(since.as_millis() as i64))
}

/// Asks a program for its version. It is remembered even when it would not say, until its file changes.
pub async fn ask((program, args): Unsure) -> (String, Version) {
    let shown = program.shown().to_string();
    let date = date(&shown).unwrap_or(Time(0));
    let version = ["--version".to_string()];
    let args = if args.is_empty() { &version[..] } else { &args };
    let args: Vec<&str> = program.script.iter().chain(args).map(String::as_str).collect();
    let said = host::command(&env::temp_dir(), &program.path, &args, Duration::from_secs(20)).await;
    let major = said.ok().and_then(|said| major(&said.stdout).or_else(|| major(&said.stderr)));
    (shown, Version { date, major })
}

/// The first number of the first `1.2.3` in a text.
fn major(text: &str) -> Option<u32> {
    text.split(|letter: char| !letter.is_ascii_digit() && letter != '.').find_map(|word| {
        let mut numbers = word.split('.').map(|number| number.parse::<u32>().ok());
        let first = numbers.next()??;
        (numbers.next()?.is_some() && numbers.next()?.is_some()).then_some(first)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_found_in_whatever_a_program_says() {
        assert_eq!(major("opencode 1.14.3 (linux-x64)"), Some(1));
        assert_eq!(major("v2.0.0-beta.1"), Some(2));
        assert_eq!(major("built on 2026.10 for glibc 2.31"), None);
        assert_eq!(major(""), None);
    }
}
