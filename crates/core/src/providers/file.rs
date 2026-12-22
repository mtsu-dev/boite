//! What a provider's file says, and what is wrong with it.

use api::{
    hooks,
    providers::{Model, Rejected},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    env,
    path::{Component, Path},
};

pub type Values = BTreeMap<String, String>;

/// Every protocol a file may name. This build may not speak all of them yet.
const PROTOCOLS: &str = "claude-sdk, codex-appserver, muse, pi, dsh, acp, echo";
const SYSTEMS: &str = "linux, macos, windows";
/// What a file has to say its agent does or does not.
const CAPABILITIES: [&str; 6] = ["approvals", "hooks", "checkpoint", "images", "planMode", "resume"];
/// What a file may say that only a client, or a part of Boite still to come, reads.
const PASSED: &str = "deprecated, experimental, modelSources, quirks, roots, shortName";

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    schema_version: u32,
    pub id: String,
    pub name: String,
    /// The protocol, whether this build has it or not.
    #[serde(rename = "protocol")]
    pub speaks: String,
    pub models: Vec<Model>,
    /// What its agent can do, besides what its protocol says.
    capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    pub env: Values,
    pub auth: Auth,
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
    /// Where it reads the hooks of a person.
    #[serde(default)]
    pub hook_sources: Vec<HookSource>,
    /// By operating system, as Rust names it.
    pub profiles: BTreeMap<String, Profile>,
    #[serde(flatten)]
    more: Map<String, Value>,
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
    /// The release that Boite can install itself.
    pub install: Option<Install>,
    pub update: Update,
    pub env: Values,
    pub unset_env: Vec<String>,
    /// Variables that keep an account of its own apart, with `{isolationDir}` for its folder.
    pub isolation: Values,
    /// The same as [`Auth::session`], on this system. An empty list: the login is not in a file.
    pub session: Option<Vec<String>>,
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    pub version: String,
    /// The only processor it runs on.
    pub arch: Option<String>,
    #[serde(default)]
    pub format: Format,
    pub url: String,
    pub sha256: String,
    /// The size of what is downloaded.
    pub archive_bytes: u64,
    pub files: Vec<InstallFile>,
    pub latest: Option<Publisher>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Zip,
    Tgz,
    /// Not an archive: the program itself.
    Binary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstallFile {
    pub path: String,
    pub bytes: u64,
}

/// Where the publisher says which release is the last, with `{version}` for it in the other addresses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publisher {
    pub version_url: String,
    pub manifest: String,
    /// What this system is called there.
    pub platform: String,
    pub url: String,
}

/// Where an executable may be.
#[derive(Deserialize)]
pub struct Place {
    pub kind: Kind,
    pub value: String,
    /// The only major version it is right for, when the same name has served two programs.
    pub major: Option<u32>,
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
pub fn read(name: &str, text: &str) -> Result<File, Rejected> {
    let mut json = serde_json::Deserializer::from_str(text);
    let wrong = |field: String, expected: String, message: String| {
        Err(Rejected { file: name.into(), field, expected, message })
    };
    let file: File = match serde_path_to_error::deserialize(&mut json) {
        Ok(file) => file,
        Err(error) if error.inner().is_data() => {
            let (path, text) = (error.path().to_string(), error.inner().to_string());
            let message = text.split(" at line ").next().unwrap_or_default().to_string();
            let missing = message.strip_prefix("missing field `").and_then(|rest| rest.strip_suffix('`'));
            let field = match missing {
                Some(field) if path == "." => field.into(),
                Some(field) => format!("{path}.{field}"),
                None => path,
            };
            let expected = message.split_once("expected ").map_or("a value", |(_, expected)| expected).to_string();
            return wrong(field, expected, message);
        }
        Err(error) => return wrong("file".into(), "valid JSON".into(), error.inner().to_string()),
    };
    match file.fault() {
        Some((field, expected)) => {
            let message = format!("{field} must be {expected}");
            wrong(field, expected, message)
        }
        None => Ok(file),
    }
}

impl File {
    pub fn can(&self, what: &str) -> bool {
        self.capabilities.get(what) == Some(&true)
    }

    /// The first field that has the right type and still makes no sense, and what it should be.
    fn fault(&self) -> Option<(String, String)> {
        let fault = |field: &str, expected: &str| Some((field.to_string(), expected.to_string()));
        let one_of = |all: &str, one: &str| all.split(", ").any(|known| known == one);
        if self.schema_version != 1 {
            return fault("schemaVersion", "1");
        }
        if !is_slug(&self.id) {
            return fault("id", "lowercase letters, digits and dashes");
        }
        if !one_of(PROTOCOLS, &self.speaks) {
            return fault("protocol", &format!("one of {PROTOCOLS}"));
        }
        if let Some(unknown) = self.more.keys().find(|name| !one_of(PASSED, name)) {
            return fault(unknown, "a field Boite knows");
        }
        if !self.more.get("shortName").is_some_and(Value::is_string) {
            return fault("shortName", "a string");
        }
        if let Some(unsaid) = CAPABILITIES.iter().find(|what| !self.capabilities.contains_key(**what)) {
            return fault(&format!("capabilities.{unsaid}"), "a boolean");
        }
        if self.profiles.is_empty() || !self.profiles.keys().all(|system| one_of(SYSTEMS, system)) {
            return fault("profiles", &format!("one or more of {SYSTEMS}"));
        }
        if self.login.as_ref().is_some_and(|login| login.command.is_empty() == login.acp.is_none()) {
            return fault("login", "either a command or acp");
        }
        if self.login.as_ref().is_some_and(|login| login.terminal && login.command.is_empty()) {
            return fault("login.terminal", "absent without a command");
        }
        if let Some(wrong) = self.profiles.values().filter_map(|profile| profile.install.as_ref()?.fault()).next() {
            return Some(wrong);
        }
        let keyed = self.shared_keys.iter().map(|shared| &shared.path);
        let shared = || self.shared.iter().flat_map(|shared| &shared.paths);
        if let Some(path) = shared().chain(keyed).chain(self.seed_files.keys()).find(|path| !is_inside(path)) {
            return fault("shared", &format!("paths inside the folder of an account, which {path} is not"));
        }
        // An account that shared its login would be the same account.
        let logins = self.profiles.values().filter_map(|profile| profile.session.as_ref()).flatten();
        if let Some(login) = logins.chain(&self.auth.session).find(|login| shared().any(|path| login.starts_with(path)))
        {
            return fault("shared", &format!("without {login}, which is the login"));
        }
        if self.hook_sources.iter().any(|from| from.variable.is_none() && !from.path.starts_with("~/")) {
            return fault("hookSources", "a variable, or a path that starts with ~/");
        }
        for model in &self.models {
            let Some(effort) = &model.effort else { continue };
            if effort.default.as_ref().is_some_and(|default| effort.levels.iter().all(|level| level.id != *default)) {
                return fault("models", &format!("a default among the effort levels of {}", model.id));
            }
        }
        None
    }
}

impl Install {
    pub fn runs_here(&self) -> bool {
        let here = match env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        };
        self.arch.as_ref().is_none_or(|arch| arch == here)
    }

    pub fn fault(&self) -> Option<(String, String)> {
        let publisher = self.latest.iter().flat_map(|latest| [&latest.version_url, &latest.manifest, &latest.url]);
        let mut addresses = publisher.chain([&self.url]);
        let sizes = || self.files.iter().map(|file| file.bytes).chain([self.archive_bytes]);
        let (field, expected) = match self {
            _ if !is_plain(&self.version) => ("version", "letters, digits, dots and dashes"),
            // What the publisher says is what the download is checked against.
            _ if !addresses.all(|address| address.starts_with("https://")) => ("url", "an https address"),
            _ if !is_digest(&self.sha256) => ("sha256", "64 hexadecimal digits"),
            _ if !sizes().all(|size| (1..1 << 40).contains(&size)) => ("files", "files with their sizes"),
            _ if self.files.is_empty() || !self.files.iter().all(|file| is_inside(&file.path)) => {
                ("files", "one or more paths inside the folder of the release")
            }
            _ => return None,
        };
        Some((format!("install.{field}"), expected.into()))
    }
}

/// A version is the name of a folder, so it is one word that cannot lead anywhere else.
pub fn is_plain(version: &str) -> bool {
    version.len() <= 128
        && version.starts_with(|first: char| first.is_ascii_alphanumeric())
        && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

pub fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn is_slug(id: &str) -> bool {
    !id.starts_with('-') && !id.is_empty() && id.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

fn is_inside(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_file_is_refused_for_the_field_that_is_wrong() {
        let right = json!({
            "schemaVersion": 1, "id": "mine", "name": "Mine", "shortName": "Mine", "protocol": "acp", "models": [],
            "capabilities": CAPABILITIES.map(|what| (what, false)).into_iter().collect::<BTreeMap<_, _>>(), "auth": { "kind": "none" },
            "profiles": { "linux": { "executable": [{ "kind": "path", "value": "mine" }] } },
        });
        assert!(read("mine.json", &right.to_string()).is_ok());
        let cases = [
            ("/id", json!("My agent"), "id", "lowercase letters, digits and dashes"),
            ("/id", json!(3), "id", "a string"),
            ("/protocol", json!("telnet"), "protocol", &*format!("one of {PROTOCOLS}")),
            ("/schemaVersion", json!(2), "schemaVersion", "1"),
            ("/capabilities/hooks", json!("yes"), "capabilities.hooks", "a boolean"),
            ("/capabilities", json!({}), "capabilities.approvals", "a boolean"),
            (
                "/profiles/linux/executable/0/kind",
                json!("snap"),
                "profiles.linux.executable[0].kind",
                "one of `path`, `file`, `npm`",
            ),
            (
                "/profiles/linux/executable/0",
                json!({ "kind": "path" }),
                "profiles.linux.executable[0].value",
                "a value",
            ),
            (
                "/profiles/linux",
                json!({ "install": { "version": "../1", "url": "", "sha256": "", "archiveBytes": 1, "files": [] } }),
                "install.version",
                "letters, digits, dots and dashes",
            ),
            ("/profiles", json!({ "beos": {} }), "profiles", &*format!("one or more of {SYSTEMS}")),
        ];
        for (at, value, field, expected) in cases {
            let mut file = right.clone();
            *file.pointer_mut(at).unwrap() = value;
            let wrong = read("mine.json", &file.to_string()).err().unwrap();
            assert_eq!((&*wrong.field, &*wrong.expected), (field, expected), "{}", wrong.message);
        }
        let mut file = right.clone();
        file["protocoll"] = json!("acp");
        assert_eq!(read("mine.json", &file.to_string()).err().unwrap().field, "protocoll");
        assert_eq!(read("mine.json", "{").err().unwrap().expected, "valid JSON");
    }
}
