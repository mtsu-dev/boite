//! Where this machine has the program that a provider's file names.

use super::{
    file::{Kind, Place, Profile},
    newest::{self, version_in},
    updates::is_of_apt,
};
use api::Time;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// What BoiteOS puts on `PATH` under the name of every agent, installed or not. It starts the one of that name which
/// comes after it.
pub const SHIM: &str = "/usr/lib/boiteos/agents/shim";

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

/// The program that a launcher starts, which works as well without it. Any other program is the one that starts.
pub fn behind(program: &str) -> String {
    let launcher = Path::new(program);
    let started = released(launcher).or_else(|| packed(launcher));
    started.map_or_else(|| program.into(), |started| started.to_string_lossy().into_owned())
}

/// `.name-version` beside the launcher says which release, and the program is `name-bin-release`. An update replaces
/// both, and leaves the launcher as it was.
fn released(launcher: &Path) -> Option<PathBuf> {
    let name = launcher.file_stem()?.to_str()?;
    let release = fs::read_to_string(launcher.with_file_name(format!(".{name}-version"))).ok()?;
    let started = format!("{name}-bin-{}{}", release.trim(), env::consts::EXE_SUFFIX);
    Some(launcher.with_file_name(started)).filter(|started| started.is_file())
}

/// The package of Codex starts a Node that stays beside the program for as long as it runs. A `codex` that leads
/// anywhere else is there for a reason of its own.
fn packed(launcher: &Path) -> Option<PathBuf> {
    let script = host::real(launcher).ok()?;
    if launcher.file_name()? != "codex" || !script.ends_with("@openai/codex/bin/codex.js") {
        return None;
    }
    let (system, target) = match host::OS {
        "linux" => ("linux", "unknown-linux-musl"),
        "macos" => ("darwin", "apple-darwin"),
        _ => return None,
    };
    let processor = if env::consts::ARCH == "x86_64" { "x64" } else { "arm64" };
    let program = format!("codex-{system}-{processor}/vendor/{}-{target}/bin/codex", env::consts::ARCH);
    let package = script.parent()?.parent()?;
    // npm has what is of one system inside the package, pnpm and Bun have it beside.
    let folders = [package.join("node_modules/@openai"), package.parent()?.to_path_buf()];
    folders.map(|folder| folder.join(&program)).into_iter().find(|program| program.is_file())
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
    /// What its updater has to find in its environment.
    pub update_env: BTreeMap<String, String>,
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
                    return Found { unsure, update_env: place.update_env.clone(), ..Found::default() };
                }
                _ => {
                    let update_env = place.update_env.clone();
                    return Found { program: Some(program), date, version, unsure: None, update_env };
                }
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
        let folders = env::var_os("PATH").map(|folders| env::split_paths(&folders).collect::<Vec<_>>());
        let is_none = stands_for_none(&path, Path::new(SHIM), &folders.unwrap_or_default());
        (!is_none).then(|| Program { path: written(&path), script: None })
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
            script.is_file().then(|| Program { path: written(&node), script: Some(written(&script)) })
        })
    }
}

/// A path as its system writes it, whichever way the descriptor has its separators.
fn written(path: &Path) -> String {
    path.components().collect::<PathBuf>().to_string_lossy().into_owned()
}

/// Whether a program is the one that this shim is, by whatever name.
pub fn leads_to(program: &Path, shim: &Path) -> bool {
    host::real(shim).is_ok_and(|shim| host::real(program).is_ok_and(|program| program == shim))
}

/// Whether a program is [the shim](SHIM) of an agent that this machine does not have.
fn stands_for_none(program: &Path, shim: &Path, folders: &[PathBuf]) -> bool {
    let is_shim = |path: &Path| leads_to(path, shim);
    let (true, Some(own), Some(name)) = (is_shim(program), program.parent(), program.file_name()) else { return false };
    let is_own = |folder: &PathBuf| host::real(folder).ok() == host::real(own).ok();
    let after = folders.iter().rposition(is_own).map_or(0, |at| at + 1);
    !folders[after..].iter().map(|folder| folder.join(name)).any(|path| path.is_file() && !is_shim(&path))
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

/// npm gives every file it installs one and the same date, so the day it came here counts too. An update leaves a wrapper
/// as it was, so it is as new as the newest of what it may start.
fn date(path: &str) -> Option<Time> {
    let day = |program: &str| {
        let about = fs::metadata(behind(program)).ok()?;
        let since = about.modified().ok().max(about.created().ok())?.duration_since(UNIX_EPOCH).ok()?;
        Some(Time(since.as_millis() as i64))
    };
    let own = day(path)?;
    Some(wrapped(path).iter().filter_map(|copy| day(copy)).fold(own, Time::max))
}

/// The copies of an agent that a wrapper first on `PATH` may start, such as one that limits what every agent takes.
/// Nobody reads which one, so they are all those of its name that come after it. None for what is no wrapper.
pub fn wrapped(program: &str) -> Vec<String> {
    let Some(name) = Path::new(program).file_name().and_then(OsStr::to_str).filter(|_| is_wrapper(program)) else {
        return vec![];
    };
    let mut found = host::places(name).map(|path| path.to_string_lossy().into_owned());
    // One that a file names outright is what it says.
    if found.next().as_deref() != Some(program) {
        return vec![];
    }
    let mut last = real(program);
    found.filter(|copy| real(copy) != std::mem::replace(&mut last, real(copy))).collect()
}

/// The copy that is installed: of a wrapper, the first program after it that is none.
pub fn unwrapped(program: &str) -> String {
    let copies = wrapped(program);
    copies.iter().find(|copy| !is_wrapper(copy)).or(copies.last()).map_or_else(|| program.into(), Clone::clone)
}

/// A script that no package manager put there.
fn is_wrapper(program: &str) -> bool {
    let mut start = [0; 2];
    let is_read = File::open(program).and_then(|mut file| file.read_exact(&mut start)).is_ok();
    let is_packed = || real(program).iter().any(|part| part == "node_modules") || is_of_apt(program);
    cfg!(unix) && is_read && start == *b"#!" && !is_packed()
}

/// Where the links to a program lead.
pub fn real(program: &str) -> PathBuf {
    host::real(program).unwrap_or_else(|_| program.into())
}

pub fn version_args(args: Vec<String>) -> Vec<String> {
    if args.is_empty() { vec!["--version".into()] } else { args }
}

/// What is remembered of a program that was asked for its version, even when it would not say, until its file changes.
pub fn said(program: &Program, text: Option<String>) -> (String, Version) {
    let shown = program.shown().to_string();
    let date = date(&shown).unwrap_or(Time(0));
    (shown, Version { date, text })
}

/// Asks a program for its version. Says why when it does not answer in time.
pub async fn ask((program, args): Unsure) -> Result<(String, Version), String> {
    let args = version_args(args);
    let args: Vec<&str> = program.script.iter().chain(&args).map(String::as_str).collect();
    let said = host::command(&env::temp_dir(), &behind(&program.path), &args, Duration::from_secs(20)).await;
    let said = said.map_err(|why| format!("Reading the version of {} failed: {why:#}", program.shown()))?;
    Ok(self::said(&program, version_in(&said.stdout).or_else(|| version_in(&said.stderr))))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_shim_is_an_agent_only_with_one_behind_it() {
        let folder = env::temp_dir().join(format!("boite-shims-{}", std::process::id()));
        let at = |inside: &str| folder.join(inside);
        for inside in ["shims", "programs"] {
            fs::create_dir_all(at(inside)).unwrap();
        }
        fs::write(at("shim"), "").unwrap();
        symlink(at("shim"), at("shims/mine")).unwrap();
        let is_none = |program: &str, folders: [&str; 2]| stands_for_none(&at(program), &at("shim"), &folders.map(at));
        assert!(is_none("shims/mine", ["shims", "programs"]));
        fs::write(at("programs/mine"), "").unwrap();
        assert!(!is_none("shims/mine", ["shims", "programs"]));
        assert!(is_none("shims/mine", ["programs", "shims"]), "it starts only what comes after it");
        assert!(!is_none("programs/mine", ["shims", "programs"]));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_package_is_started_by_what_it_says_of_itself() {
        let folder = env::temp_dir().join(format!("boite-packages-{}", std::process::id()));
        let packages = folder.join("lib/node_modules");
        fs::create_dir_all(folder.join("bin")).unwrap();
        fs::write(folder.join("bin/node"), "").unwrap();
        let put = |package: &str, about: Value| {
            fs::create_dir_all(packages.join(package)).unwrap();
            fs::write(packages.join(package).join("package.json"), about.to_string()).unwrap();
            fs::write(packages.join(package).join("cli.js"), "").unwrap();
        };
        put("one", json!({ "name": "one", "bin": "./cli.js" }));
        put("@a/two", json!({ "name": "@a/two", "bin": { "two": "cli.js" } }));
        put("other", json!({ "name": "another", "bin": "cli.js" }));
        put("outside", json!({ "name": "outside", "bin": "../one/cli.js" }));
        put("empty", json!({ "name": "empty", "bin": "gone.js" }));
        let versions = Versions::default();
        let search = Search { packages: vec![packages.clone()], ..Search::new(&versions) };
        let script = |value: &str| search.package(&Profile::default(), value).and_then(|program| program.script);
        let at = |package: &str| Some(packages.join(package).join("cli.js").to_string_lossy().into_owned());
        for value in ["one", "one#one"] {
            assert_eq!(script(value), at("one"), "one bin has no name to look for");
        }
        assert_eq!([script("@a/two"), script("@a/two#two")], [at("@a/two"), at("@a/two")]);
        for value in ["@a/two#three", "other", "outside", "empty", "nowhere"] {
            assert_eq!(script(value), None, "{value}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
