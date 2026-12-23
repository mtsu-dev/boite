//! Where this machine has the program that a provider's file names.

use super::{
    file::{Kind, Place, Profile},
    newest::{self, version_in},
};
use api::Time;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Component, Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// What the `{places}` of one provider's file stand for.
pub struct Places(Vec<(&'static str, String)>);

impl Places {
    /// `release` is the folder of the release that Boite installed itself, `program` this very program.
    pub fn new(release: Option<&Path>, program: &Path) -> Self {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let known = [
            ("{home}", env::home_dir().map(|home| text(&home))),
            ("{appdata}", env::var("APPDATA").ok()),
            ("{agentsDir}", release.map(text)),
            ("{shippedDir}", program.parent().map(text)),
            ("{browserNoop}", Some(host::NO_BROWSER.into())),
        ];
        Self(known.into_iter().filter_map(|(place, value)| Some((place, value?))).collect())
    }

    /// The text with its places filled in, or `None` when it names one this machine does not have.
    pub fn fill(&self, text: &str) -> Option<String> {
        let filled = self.0.iter().fold(text.to_string(), |text, (place, value)| text.replace(place, value));
        let unknown = ["{home}", "{appdata}", "{agentsDir}", "{shippedDir}", "{npmRoot}", "{isolationDir}"];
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

/// What a launcher starts: `.name-version` beside it says which release, and the program is `name-bin-release`. An
/// update replaces both, and leaves the launcher as it was. Any other program is the one that starts.
pub fn behind(program: &str) -> String {
    let started = || {
        let launcher = Path::new(program);
        let name = launcher.file_stem()?.to_str()?;
        let release = fs::read_to_string(launcher.with_file_name(format!(".{name}-version"))).ok()?;
        let started = format!("{name}-bin-{}{}", release.trim(), env::consts::EXE_SUFFIX);
        Some(launcher.with_file_name(started)).filter(|started| started.is_file())
    };
    started().map_or_else(|| program.into(), |started| started.to_string_lossy().into_owned())
}

/// The version of a program, as of the date of its file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    date: Time,
    /// `None` when it would not say.
    pub text: Option<String>,
}

pub type Versions = BTreeMap<String, Version>;

/// A program to ask for its version, and the arguments that do.
pub type Unsure = (Program, Vec<String>);

/// What this machine has of an agent.
#[derive(Default)]
pub struct Found {
    pub program: Option<Program>,
    /// The date of its file.
    pub date: Option<Time>,
    /// `None` until it is asked, and again once its file changed.
    pub version: Option<Version>,
    /// The program that is the right one only in a certain version, which nobody asked yet.
    pub unsure: Option<Unsure>,
}

impl Found {
    /// The version as its program says it.
    pub fn says(&self) -> Option<&str> {
        self.version.as_ref()?.text.as_deref()
    }
}

pub struct Search<'a> {
    versions: &'a Versions,
    /// Where the package managers of Node keep what they install for every project.
    packages: Vec<PathBuf>,
}

impl<'a> Search<'a> {
    pub fn new(versions: &'a Versions) -> Self {
        Self { versions, packages: packages() }
    }

    /// The first place of a file that leads to a program.
    pub fn find(&self, profile: &Profile, places: &Places) -> Found {
        let detect = &profile.detect;
        if detect.command.as_deref().is_some_and(|name| profile.locate(name).is_err())
            || detect.file.as_deref().is_some_and(|file| self.file(profile, file, places).is_none())
        {
            return Found::default();
        }
        for place in &profile.executable {
            let Some(program) = self.look(profile, place, places) else { continue };
            let date = date(program.shown());
            let known = self.versions.get(program.shown());
            let version = known.filter(|version| version.date == date.unwrap_or(Time(0))).cloned();
            match (place.major, &version) {
                (Some(major), Some(version)) if version.text.as_deref().and_then(newest::major) != Some(major) => {}
                // The places after it are right only when this one is not.
                (Some(_), None) => {
                    let unsure = Some((program, profile.update.version_args.clone()));
                    return Found { unsure, ..Found::default() };
                }
                _ => return Found { program: Some(program), date, version, unsure: None },
            }
        }
        Found::default()
    }

    fn look(&self, profile: &Profile, place: &Place, places: &Places) -> Option<Program> {
        let path = match place.kind {
            Kind::Path => profile.locate(&place.value).ok()?,
            Kind::File => self.file(profile, &place.value, places)?,
            Kind::Npm => return self.package(profile, &place.value),
        };
        Some(Program { path: path.to_string_lossy().into_owned(), script: None })
    }

    /// The folders of packages, first the one beside what `PATH` has of this agent, whatever put it there.
    fn packages(&self, profile: &Profile) -> impl Iterator<Item = PathBuf> {
        let names = profile.executable.iter().filter_map(|place| match place.kind {
            Kind::Path => Some(place.value.as_str()),
            Kind::Npm => place.value.split_once('#').map(|(_, name)| name),
            Kind::File => None,
        });
        names.filter_map(beside).flatten().chain(self.packages.iter().cloned())
    }

    fn file(&self, profile: &Profile, value: &str, places: &Places) -> Option<PathBuf> {
        let is_there = |path: &PathBuf| path.is_file();
        let Some(inside) = value.strip_prefix("{npmRoot}/") else {
            return places.fill(value).map(PathBuf::from).filter(is_there);
        };
        self.packages(profile).map(|folder| folder.join(inside)).find(is_there)
    }

    /// `package#program`, as its `package.json` says where the program is.
    fn package(&self, profile: &Profile, value: &str) -> Option<Program> {
        let (package, name) = value.split_once('#').unwrap_or((value, ""));
        self.packages(profile).find_map(|packages| {
            let folder = packages.join(package);
            let about: Value = serde_json::from_slice(&fs::read(folder.join("package.json")).ok()?).ok()?;
            let script = match &about["bin"] {
                Value::Object(all) if name.is_empty() => all.values().next()?,
                Value::Object(all) => all.get(name)?,
                one => one,
            };
            let script = Path::new(script.as_str()?.trim_start_matches("./"));
            // A package may not have Boite run what is outside of it.
            let is_inside = script.components().all(|part| matches!(part, Component::Normal(_)));
            if !is_inside || about["name"] != package {
                return None;
            }
            let script = folder.join(script);
            // The Node that the package was installed with, before any other.
            let own = [packages.join("../../bin/node"), packages.join("../node.exe")];
            let is_there = |node: &PathBuf| node.is_file();
            let node = own.into_iter().find(is_there).or_else(|| host::locate("node"));
            let node = node.or_else(|| usual_nodes().find(is_there)).or_else(|| host::locate("bun"))?;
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
    all.extend(["npm", "node"].into_iter().filter_map(beside).flatten());
    all.extend(pnpm.into_iter().flatten().map(|pnpm| pnpm.join("global/5/node_modules")));
    all.push(bun.join("install/global/node_modules"));
    all.push(home.join(".npm-global/lib/node_modules"));
    all.extend(["/usr/local", "/opt/homebrew", "/usr"].map(|prefix| Path::new(prefix).join("lib/node_modules")));
    all.retain(|folder| folder.is_dir());
    all
}

/// Where Node is on most machines, for whoever starts Boite without the `PATH` of a shell.
fn usual_nodes() -> impl Iterator<Item = PathBuf> {
    let programs = env::var_os("ProgramFiles").map(|programs| Path::new(&programs).join("nodejs/node.exe"));
    let unix = ["/usr/local/bin/node", "/opt/homebrew/bin/node", "/usr/bin/node"].map(PathBuf::from);
    programs.into_iter().chain(unix)
}

/// Where the packages are, on Windows and elsewhere, of what installed the program that `PATH` has by this name.
fn beside(name: &str) -> Option<[PathBuf; 2]> {
    let folder = host::real(host::locate(name)?).ok()?.parent()?.to_path_buf();
    Some([folder.join("node_modules"), folder.join("../lib/node_modules")])
}

fn date(path: &str) -> Option<Time> {
    let since = fs::metadata(behind(path)).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Time(since.as_millis() as i64))
}

/// Asks a program for its version, which is remembered even when it would not say, until its file changes. `None` when it
/// does not answer in time.
pub async fn ask((program, args): Unsure) -> Option<(String, Version)> {
    let shown = program.shown().to_string();
    let date = date(&shown).unwrap_or(Time(0));
    let version = ["--version".to_string()];
    let args = if args.is_empty() { &version[..] } else { &args };
    let args: Vec<&str> = program.script.iter().chain(args).map(String::as_str).collect();
    let said = host::command(&env::temp_dir(), &behind(&program.path), &args, Duration::from_secs(20)).await.ok()?;
    let text = version_in(&said.stdout).or_else(|| version_in(&said.stderr));
    Some((shown, Version { date, text }))
}
