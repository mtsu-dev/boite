//! What a provider's file says, and what is wrong with it.

mod field;
mod install;
mod pi;
mod profile;
mod share;
mod whole;

pub use install::{Format, Install, InstallFile, is_digest, is_plain};

use api::{hooks, policy::Fault, providers::Model};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};

pub type Values = BTreeMap<String, String>;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub id: String,
    pub name: String,
    pub short_name: String,
    /// The protocol, whether this build has it or not.
    #[serde(rename = "protocol")]
    pub speaks: String,
    pub models: Vec<Model>,
    /// What its agent can do, besides what its protocol says.
    capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    pub env: Values,
    pub auth: Auth,
    /// Folders that are all its own, logins and all.
    #[serde(default)]
    pub roots: Vec<String>,
    pub login: Option<Login>,
    #[serde(default)]
    pub isolation: Isolation,
    /// What an account of its own takes from the person's folder: whole files and folders, or keys of a JSON file.
    #[serde(default)]
    pub shared: Vec<Shared>,
    #[serde(default)]
    pub shared_keys: Vec<SharedKeys>,
    /// Files an account of its own starts with, by path.
    #[serde(default)]
    pub seed_files: Values,
    /// The files where a person adds models to those it lists.
    #[serde(default)]
    pub model_sources: Vec<ModelSource>,
    /// Where it reads the hooks of a person.
    #[serde(default)]
    pub hook_sources: Vec<HookSource>,
    /// What it does unlike any other of its protocol, by name.
    #[serde(default)]
    pub quirks: Vec<String>,
    /// By operating system, as Rust names it.
    pub profiles: BTreeMap<String, Profile>,
}

#[derive(Default, Deserialize)]
pub struct Auth {
    pub kind: AuthKind,
    /// The files that are there once someone signed in.
    #[serde(default)]
    pub session: Vec<String>,
    pub sqlite: Option<Sqlite>,
    /// It also works for someone who did not.
    #[serde(default)]
    pub optional: bool,
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum AuthKind {
    #[default]
    None,
    OauthCli,
    ApiKey,
}

/// A database that has a row in one of its tables once someone signed in.
#[derive(Deserialize)]
pub struct Sqlite {
    pub file: String,
    pub tables: Vec<String>,
}

#[derive(Default, Deserialize)]
pub struct Login {
    #[serde(default)]
    pub command: Vec<String>,
    pub acp: Option<AcpLogin>,
    /// It draws a whole screen, which takes a terminal.
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub env: Values,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpLogin {
    pub method_id: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Isolation {
    pub always_isolated: bool,
}

#[derive(Deserialize)]
pub struct Shared {
    pub variable: String,
    pub paths: Vec<String>,
    /// Files whose text names others of `paths` by their full path.
    #[serde(default)]
    pub retarget: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
pub struct SharedKeys {
    pub variable: String,
    pub path: String,
    /// Where the file is for someone who never set `variable`, when that is not in its folder.
    pub home: Option<String>,
    pub keys: Vec<String>,
}

#[derive(Deserialize)]
pub struct ModelSource {
    /// Whose folder `path` is in. Without it, `path` starts with `~/`.
    pub variable: Option<String>,
    pub path: String,
}

#[derive(Deserialize)]
pub struct HookSource {
    /// Whose folder `path` is in. Without it, `path` starts with `~/`.
    pub variable: Option<String>,
    pub path: String,
    pub format: hooks::Format,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub detect: Detect,
    pub executable: Vec<Place>,
    pub launch: Launch,
    /// The release that Boite can install itself: the one for this machine, where the file has one for each processor.
    #[serde(deserialize_with = "install::for_here")]
    pub install: Option<Install>,
    pub update: Update,
    pub env: Values,
    pub unset_env: Vec<String>,
    /// Variables that keep an account of its own apart, with `{isolationDir}` for its folder.
    pub isolation: Values,
    /// The same as [`Auth::session`], on this system. An empty list: the login is not in a file.
    pub session: Option<Vec<String>>,
}

impl Profile {
    /// Where a name leads in `PATH`. What starts an agent there may be a script on Windows, which is no program unless
    /// this names one itself. The error is that script, if it is all there is.
    pub fn locate(&self, name: &str) -> Result<PathBuf, Option<PathBuf>> {
        let is_script = |place: &Place| matches!(place.kind, Kind::File) && place.value.ends_with(".cmd");
        if self.executable.iter().any(is_script) { host::locate(name).ok_or(None) } else { host::locate_program(name) }
    }

    /// The script that is all this machine has of it.
    pub fn script(&self) -> Option<PathBuf> {
        let names = self.executable.iter().filter(|place| matches!(place.kind, Kind::Path));
        names.filter_map(|place| self.locate(&place.value).err()?).next()
    }
}

/// What has to be there besides the executable.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Detect {
    pub command: Option<String>,
    pub file: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Launch {
    pub args: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Update {
    pub version_args: Vec<String>,
    /// How it updates itself.
    pub args: Vec<String>,
    /// The package whose last version is the last of the agent.
    pub latest_npm: Option<String>,
    /// How it says itself which version is the last.
    pub latest_args: Vec<String>,
    /// What takes the place of a copy that no installer looks after.
    pub standalone: Option<Standalone>,
}

/// The package of npm that has the program for this system, and where in there. `{arch}` is the processor.
#[derive(Deserialize)]
pub struct Standalone {
    pub npm: String,
    pub path: String,
}

/// Where an executable may be.
#[derive(Deserialize)]
pub struct Place {
    pub kind: Kind,
    pub value: String,
    /// The only major version it is right for, when the same name has served two programs.
    pub major: Option<u32>,
    /// What its updater has to find in its environment.
    #[serde(default, rename = "updateEnv")]
    pub update_env: Values,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A name to look up in `PATH`.
    Path,
    /// A file, with `{places}` in its path.
    File,
    /// `package#program`, installed by a package manager of Node.
    Npm,
}

/// Reads a file, or says what is wrong with it.
pub fn read(name: &str, text: &str) -> Result<File, Fault> {
    let wrong = |expected: &str, error: serde_json::Error| Fault {
        file: name.into(),
        field: "file".into(),
        expected: expected.into(),
        message: error.to_string(),
    };
    let value: Value = serde_json::from_str(text).map_err(|error| wrong("valid JSON", error))?;
    whole::check(&value).map_err(|wrong| wrong.of(name))?;
    api::from_value(&value).map_err(|error| wrong("what Boite can read", error))
}

impl File {
    pub fn can(&self, what: &str) -> bool {
        self.capabilities.get(what) == Some(&true)
    }

    pub fn is(&self, quirk: &str) -> bool {
        self.quirks.iter().any(|known| known == quirk)
    }
}

pub fn is_slug(id: &str) -> bool {
    !id.starts_with('-') && !id.is_empty() && id.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_file_is_refused_for_the_field_that_is_wrong() {
        let path = json!({ "kind": "path", "value": "mine" });
        let right = json!({
            "schemaVersion": 1, "id": "mine", "name": "Mine", "shortName": "Mine", "protocol": "acp", "models": [],
            "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": false,
                "planMode": false, "resume": true },
            "auth": { "kind": "none" },
            "roots": ["{isolationDir}"], "profiles": { "linux": { "executable": [path] } },
        });
        read("mine.json", &right.to_string()).map_err(|wrong| wrong.message).unwrap();
        let archive = json!({ "version": "1.0.0", "url": "ftp://", "sha256": "", "archiveBytes": 1, "files": [] });
        let cases = [
            ("/id", json!("My agent"), "id", "lowercase letters, digits and dashes"),
            ("/protocol", json!("telnet"), "protocol", "one of: claude-sdk, codex-appserver, muse, pi, dsh, acp, echo"),
            ("/schemaVersion", json!(2), "schemaVersion", "the number 1"),
            ("/capabilities/hooks", json!("yes"), "capabilities.hooks", "a boolean"),
            ("/capabilities", json!({}), "capabilities.approvals", "a boolean"),
            ("/protocoll", json!("acp"), "protocoll", ""),
            ("/profiles/linux/executable/0/kind", json!("snap"), "profiles.linux.executable[0].kind", ""),
            ("/profiles/linux/executable/0/value", json!(3), "profiles.linux.executable[0].value", ""),
            ("/profiles/linux/install", archive.clone(), "profiles.linux.install.url", "an http or https url"),
            ("/profiles/linux/install", json!([archive]), "profiles.linux.install[0].url", "an http or https url"),
            ("/profiles/linux/install", json!([]), "profiles.linux.install", "a release, or one for each processor"),
        ];
        for (at, value, field, expected) in cases {
            let mut file = right.clone();
            match file.pointer_mut(at) {
                Some(old) => *old = value,
                None => {
                    let (parent, name) = at.rsplit_once('/').unwrap();
                    file.pointer_mut(parent).unwrap()[name] = value;
                }
            }
            let wrong = read("mine.json", &file.to_string()).err().unwrap();
            assert_eq!(wrong.field, field, "{}", wrong.message);
            assert!(expected.is_empty() || wrong.expected == expected, "{field}: {}", wrong.expected);
        }
        assert_eq!(read("mine.json", "{").err().unwrap().field, "file");
    }

    #[test]
    fn what_an_account_shares_and_reads_stays_apart_from_its_login() {
        let isolation = json!({ "MINE_HOME": "{isolationDir}", "XDG_CONFIG_HOME": "{isolationDir}/config" });
        let profile = json!({ "executable": [{ "kind": "path", "value": "mine" }], "isolation": isolation });
        let file = |more: &Value| {
            let mut file = json!({
                "schemaVersion": 1, "id": "mine", "name": "Mine", "shortName": "Mine", "protocol": "acp", "models": [],
                "capabilities": { "approvals": true, "hooks": true, "checkpoint": false, "images": false,
                    "planMode": false, "resume": true },
                "auth": { "kind": "oauth-cli", "session": ["auth.json", "config/mine/token.json"] },
                "seedFiles": { "seeded/settings.json": "{}" }, "roots": ["{isolationDir}"],
                "profiles": { "windows": profile, "linux": profile, "macos": profile },
            });
            file.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            file
        };
        let refusal = |more: Value| {
            let wrong = read("mine.json", &file(&more).to_string()).err().unwrap_or_else(|| panic!("{more} was taken"));
            (wrong.field, wrong.message)
        };
        let of = |variable: &str, path: &str| json!({ "variable": variable, "path": path });
        let with = |mut source: Value, name: &str, value: Value| {
            source[name] = value;
            source
        };
        let shares = |variable: &str, path: &str| json!({ "shared": [{ "variable": variable, "paths": [path] }] });
        let events = |source: Value| json!({ "hookSources": [with(source, "format", json!("events"))] });
        let models = |source: Value| json!({ "modelSources": [source] });
        let keys = |source: Value, keys: Value| json!({ "sharedKeys": [with(source, "keys", keys)] });

        let share = json!({ "variable": "MINE_HOME", "paths": ["settings.json", "hooks"],
            "retarget": { "settings.json": ["hooks"] } });
        let state = with(of("MINE_HOME", "state.json"), "home", json!("~/.mine.json"));
        for right in [
            json!({ "shared": [share] }),
            events(of("MINE_HOME", "hooks")),
            events(json!({ "path": "~/.claude/settings.json" })),
            models(of("MINE_HOME", "config.toml")),
            models(json!({ "path": "~/.mine/models.json" })),
            keys(state.clone(), json!(["servers"])),
        ] {
            assert!(read("mine.json", &file(&right).to_string()).is_ok(), "{right}");
        }

        let stray = json!({ "variable": "MINE_HOME", "paths": ["a"], "retarget": { "b": ["a"] } });
        for (more, field) in [
            (shares("MINE_HOME", "auth.json"), "shared[0].paths[0]"),
            // This one is below `config`, where a login is.
            (shares("XDG_CONFIG_HOME", "mine"), "shared[0].paths[0]"),
            (shares("MINE_HOME", "seeded"), "shared[0].paths[0]"),
            (shares("MINE_HOME", "../elsewhere"), "shared[0].paths[0]"),
            (shares("MINE_HOME", "C:/Users"), "shared[0].paths[0]"),
            (shares("OTHER_HOME", "x"), "shared[0].variable"),
            (json!({ "shared": [stray] }), "shared[0].retarget.b"),
            (events(json!({ "path": "/etc/hooks.json" })), "hookSources[0].path"),
            (
                json!({ "hookSources": [with(of("MINE_HOME", "hooks"), "format", json!("yaml"))] }),
                "hookSources[0].format",
            ),
            (models(json!({ "path": "/etc/mine.toml" })), "modelSources[0].path"),
            (models(of("MINE_HOME", "../config.toml")), "modelSources[0].path"),
            (models(of("OTHER_HOME", "config.toml")), "modelSources[0].variable"),
            (models(with(of("MINE_HOME", "config.toml"), "format", json!("events"))), "modelSources[0].format"),
            (keys(of("MINE_HOME", "auth.json"), json!(["a"])), "sharedKeys[0].path"),
            (keys(of("OTHER_HOME", "state.json"), json!(["a"])), "sharedKeys[0].variable"),
            (keys(state.clone(), json!([])), "sharedKeys[0].keys"),
            (keys(state.clone(), json!(["__proto__"])), "sharedKeys[0].keys[0]"),
            (keys(with(state, "home", json!("/etc/state.json")), json!(["a"])), "sharedKeys[0].home"),
        ] {
            assert_eq!(refusal(more.clone()).0, field, "{more}");
        }

        let mut outside = file(&shares("MINE_HOME", "settings.json"));
        outside["profiles"]["linux"]["isolation"]["MINE_HOME"] = json!("~/.mine");
        let wrong = read("mine.json", &outside.to_string()).err().unwrap();
        assert_eq!(
            (&*wrong.field, &*wrong.expected),
            ("shared[0].variable", "a variable every profile sets under {isolationDir}")
        );
        assert!(wrong.message.contains("linux profile sets to ~/.mine"), "{}", wrong.message);
        let mut deaf = file(&events(of("MINE_HOME", "hooks")));
        deaf["capabilities"]["hooks"] = json!(false);
        let wrong = read("mine.json", &deaf.to_string()).err().unwrap();
        assert_eq!((&*wrong.field, &*wrong.expected), ("hookSources", "capabilities.hooks set to true"));
    }
}
