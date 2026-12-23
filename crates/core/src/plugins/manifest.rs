//! Reads a `boite-plugin.json`. Whatever it does not know or cannot use is refused with the file, the field and what
//! was expected there, and never passed over: what a person agrees to is all that there is.

use super::settings;
use api::plugins::{BUILT_IN, Manifest, Rejected, permissions::Permission};
use serde_json::{Map, Value, json};

pub const FILE: &str = "boite-plugin.json";
/// A manifest has its skills in it.
pub const LARGEST: usize = 256 << 10;
const LARGEST_FIRST: usize = 64 << 10;

pub const PLATFORMS: [&str; 6] = ["win32-x64", "win32-arm64", "darwin-x64", "darwin-arm64", "linux-x64", "linux-arm64"];
/// The one key of a script, which is the same for all of them.
pub const ANY: &str = "any";
const POOLS: [&str; 11] =
    ["antigravity", "claude", "codex", "dsh", "grok", "hermes", "muse", "opencode", "opencode-v2", "pi", "vibe"];
/// Had accounts once. A manifest of then is still read, without it.
const RETIRED: &str = "antigravity-cli";
/// `todos` was one permission before it was two.
const OLD_TODOS: &str = "todos";

const FIELDS: [&str; 12] = [
    "schema",
    "id",
    "name",
    "version",
    "description",
    "homepage",
    "executable",
    "artifacts",
    "provides",
    "runtime",
    "permissions",
    "settings",
];
const FEATURES: [&str; 9] = [
    "accountPools",
    "desktopApp",
    "gateway",
    "service",
    "commands",
    "skills",
    "prompt",
    "slashCommands",
    "ui",
];
/// What needs a program.
const RUNNING: [&str; 5] = ["accountPools", "desktopApp", "gateway", "service", "commands"];

pub type Checked<T = ()> = Result<T, Rejected>;

/// Where a manifest is, for what is said about it.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub file: &'a str,
    /// Set for one that is a part of another file: `manifest.`
    pub within: &'a str,
    /// It runs where its author writes it, so it may have nothing to download.
    pub is_dev: bool,
}

impl<'a> Place<'a> {
    pub fn repository() -> Place<'static> {
        Place { file: FILE, within: "", is_dev: false }
    }

    pub fn refuse<T>(self, field: &str, expected: impl Into<String>, found: Option<&Value>) -> Checked<T> {
        Err(self.refusal(field, expected, &described(found)))
    }

    pub fn refusal(self, field: &str, expected: impl Into<String>, found: &str) -> Rejected {
        let (field, expected) = (format!("{}{field}", self.within), expected.into());
        let message = format!("{}: {field} must be {expected}, found {found}", self.file);
        Rejected { file: self.file.into(), field, expected, message }
    }

    pub fn keys(self, value: &Map<String, Value>, within: &str, known: &[&str]) -> Checked {
        match value.keys().find(|key| !known.contains(&key.as_str())) {
            Some(key) => {
                self.refuse(&format!("{within}{key}"), format!("one of {}", known.join(", ")), Some(&json!(key)))
            }
            None => Ok(()),
        }
    }

    pub fn object(self, value: Option<&'a Value>, field: &str, expected: &str) -> Checked<&'a Map<String, Value>> {
        value.and_then(Value::as_object).map_or_else(|| self.refuse(field, expected, value), Ok)
    }

    /// A text that `fits`.
    fn fitting(
        self,
        value: Option<&'a Value>,
        field: &str,
        expected: impl Into<String>,
        fits: impl Fn(&str) -> bool,
    ) -> Checked<&'a str> {
        value.and_then(Value::as_str).filter(|text| fits(text)).map_or_else(|| self.refuse(field, expected, value), Ok)
    }

    /// One line.
    pub fn text(self, value: Option<&'a Value>, field: &str, most: usize) -> Checked<&'a str> {
        self.fitting(value, field, format!("a string of 1 to {most} characters, no control characters"), |text| {
            !text.trim().is_empty() && text.chars().count() <= most && !text.contains(|c: char| c.is_ascii_control())
        })
    }

    /// Several lines.
    fn body(self, value: Option<&'a Value>, field: &str, most: usize) -> Checked<&'a str> {
        let expected = format!("text of 1 to {most} bytes, no control characters but tabs and line breaks");
        self.fitting(value, field, expected, |text| {
            let is_odd = |c: char| c.is_ascii_control() && !matches!(c, '\t' | '\n' | '\r');
            !text.trim().is_empty() && text.len() <= most && !text.contains(is_odd)
        })
    }

    fn https(self, value: Option<&'a Value>, field: &str) -> Checked<&'a str> {
        let fits = |text: &str| text.len() <= 2048 && https(text).is_ok();
        self.fitting(value, field, "an https URL with a host and no credentials", fits)
    }

    fn name(self, value: Option<&'a Value>, field: &str) -> Checked<&'a str> {
        let expected = "lowercase words of letters and digits joined by hyphens, starting with a letter, 1 to 40 \
                        characters";
        let name = self.fitting(value, field, expected, is_name)?;
        if name.len() > 40 { self.refuse(field, "at most 40 characters", value) } else { Ok(name) }
    }

    /// Entries that each have a name of their own.
    fn named(
        self,
        value: &'a Value,
        field: &str,
        keys: &[&str],
        read: impl Fn(&'a Map<String, Value>, &str) -> Checked,
    ) -> Checked {
        let entries = value.as_array().filter(|entries| (1..=20).contains(&entries.len()));
        let Some(entries) = entries else { return self.refuse(field, "an array of 1 to 20 objects", Some(value)) };
        let mut seen = vec![];
        for (index, entry) in entries.iter().enumerate() {
            let at = format!("{field}[{index}]");
            let entry = self.object(Some(entry), &at, &format!("an object with {}", keys.join(", ")))?;
            self.keys(entry, &format!("{at}."), keys)?;
            let name = self.name(entry.get("name"), &format!("{at}.name"))?;
            read(entry, &at)?;
            if seen.contains(&name) {
                let expected = format!("a name no other entry of {field} takes");
                return self.refuse(&format!("{at}.name"), expected, entry.get("name"));
            }
            seen.push(name);
        }
        Ok(())
    }

    fn provides(self, value: Option<&'a Value>, schema: u64) -> Checked {
        let features = if schema == 1 { &FEATURES[..3] } else { &FEATURES[..] };
        let expected = format!("an object naming at least one of {}", features.join(", "));
        let provides = self.object(value, "provides", &expected)?;
        if provides.is_empty() {
            return self.refuse("provides", expected, value);
        }
        self.keys(provides, "provides.", features)?;
        for (feature, value) in provides {
            let field = &format!("provides.{feature}");
            match feature.as_str() {
                "accountPools" => self.pools(value)?,
                "commands" => self.named(value, field, &["name", "description", "usage"], |command, at| {
                    let name = command.get("name");
                    if BUILT_IN.iter().any(|own| name.is_some_and(|name| name == own)) {
                        return self.refuse(
                            &format!("{at}.name"),
                            "a name no built-in boite command takes",
                            name,
                        );
                    }
                    self.described(command, at, "usage", 200)
                })?,
                "skills" => self.named(value, field, &["name", "description", "body"], |skill, at| {
                    self.text(skill.get("description"), &format!("{at}.description"), 200)?;
                    self.body(skill.get("body"), &format!("{at}.body"), 32 << 10).map(drop)
                })?,
                "slashCommands" => {
                    self.named(value, field, &["name", "description", "hint", "prompt"], |command, at| {
                        self.body(command.get("prompt"), &format!("{at}.prompt"), 8 << 10)?;
                        self.described(command, at, "hint", 60)
                    })?;
                }
                "prompt" => {
                    let prompt = self.body(Some(value), field, 4000)?;
                    if prompt.chars().count() > 1000 {
                        return self.refuse(field, "at most 1000 characters", Some(value));
                    }
                }
                "ui" => self.interface(value)?,
                _ => {
                    let block = self.object(Some(value), field, "an empty object")?;
                    if let Some(key) = block.keys().next() {
                        let expected = format!("absent: {feature} takes no fields");
                        return self.refuse(&format!("{field}.{key}"), expected, Some(&json!(key)));
                    }
                }
            }
        }
        Ok(())
    }

    /// The description of an entry, and one more line that it may have.
    fn described(self, entry: &'a Map<String, Value>, at: &str, more: &str, most: usize) -> Checked {
        self.text(entry.get("description"), &format!("{at}.description"), 200)?;
        entry.get(more).map_or(Ok(()), |line| self.text(Some(line), &format!("{at}.{more}"), most).map(drop))
    }

    fn pools(self, value: &'a Value) -> Checked {
        let field = "provides.accountPools";
        let pools = self.object(Some(value), field, "an object with providers")?;
        self.keys(pools, &format!("{field}."), &["providers"])?;
        let expected = format!("a non-empty array of distinct provider ids among {}", POOLS.join(", "));
        let providers = pools.get("providers");
        let all = providers.and_then(Value::as_array).filter(|all| !all.is_empty());
        let Some(all) = all else { return self.refuse(&format!("{field}.providers"), expected, providers) };
        for (index, provider) in all.iter().enumerate() {
            let is_known = provider.as_str().is_some_and(|id| POOLS.contains(&id) || id == RETIRED);
            if !is_known || all[..index].contains(provider) {
                return self.refuse(&format!("{field}.providers[{index}]"), expected, Some(provider));
            }
        }
        Ok(())
    }

    fn interface(self, value: &'a Value) -> Checked {
        let expected = "an object with script, style or both";
        let files = self.object(Some(value), "provides.ui", expected)?;
        if files.is_empty() {
            return self.refuse("provides.ui", expected, Some(value));
        }
        self.keys(files, "provides.ui.", &["script", "style"])?;
        for (key, path) in files {
            let (endings, words): (&[_], _) =
                if key == "script" { (&[".js", ".mjs"], ".js or .mjs") } else { (&[".css"], ".css") };
            let expected = format!(
                "a path inside the repository ending in {words}: letters, digits, ., _, - and /, no .. and no leading /"
            );
            self.fitting(Some(path), &format!("provides.ui.{key}"), expected, |path| {
                is_inside(path) && endings.iter().any(|ending| path.ends_with(ending))
            })?;
        }
        Ok(())
    }

    fn artifacts(self, value: Option<&'a Value>, is_script: bool) -> Checked {
        let platforms = if is_script { &[ANY][..] } else { &PLATFORMS[..] };
        let expected = if is_script {
            format!("an object with the one key {ANY}: a bun plugin ships one file for every machine")
        } else {
            format!("an object keyed by at least one of {}", platforms.join(", "))
        };
        let artifacts = self.object(value, "artifacts", &expected)?;
        if artifacts.is_empty() || is_script && !artifacts.keys().eq([ANY]) {
            return self.refuse("artifacts", expected, value);
        }
        self.keys(artifacts, "artifacts.", platforms)?;
        for (platform, value) in artifacts {
            let field = format!("artifacts.{platform}");
            let artifact = self.object(Some(value), &field, "an object with url and sha256")?;
            self.keys(artifact, &format!("{field}."), &["url", "sha256"])?;
            self.https(artifact.get("url"), &format!("{field}.url"))?;
            let is_digest = |text: &str| text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            let expected = "64 lowercase hexadecimal characters";
            self.fitting(artifact.get("sha256"), &format!("{field}.sha256"), expected, is_digest)?;
        }
        Ok(())
    }

    fn permissions(self, value: &'a Value) -> Checked<Vec<&'static str>> {
        let names: Vec<_> = Permission::ALL.iter().map(|one| one.name()).collect();
        let expected = format!(
            "an array of distinct permissions among {} (or {OLD_TODOS}, their older names)",
            names.join(", ")
        );
        let Some(asked) = value.as_array() else { return self.refuse("permissions", expected, Some(value)) };
        let mut all = vec![];
        for (index, one) in asked.iter().enumerate() {
            let meant = match one.as_str() {
                Some(OLD_TODOS) => vec!["todos.read", "todos.write"],
                name => names.iter().copied().filter(|known| name == Some(known)).collect(),
            };
            if meant.is_empty() || asked[..index].contains(one) {
                return self.refuse(&format!("permissions[{index}]"), expected, Some(one));
            }
            all.extend(meant.into_iter().filter(|name| !all.contains(name)).collect::<Vec<_>>());
        }
        Ok(all)
    }

    /// The manifest that `raw` is.
    pub fn manifest(self, raw: &'a Value) -> Checked<Manifest> {
        let Some(fields) = raw.as_object() else {
            let whole = Self { within: "", ..self };
            let field = if self.within.is_empty() { "(root)" } else { self.within.trim_end_matches('.') };
            return whole.refuse(field, "a JSON object", Some(raw));
        };
        let schema = match fields.get("schema").and_then(Value::as_u64) {
            Some(schema @ (1 | 2)) => schema,
            _ => return self.refuse("schema", "1 or 2", fields.get("schema")),
        };
        self.keys(fields, "", if schema == 1 { &FIELDS[..9] } else { &FIELDS })?;
        let expected = "lowercase letters, digits and inner hyphens, 1 to 64 characters";
        self.fitting(fields.get("id"), "id", expected, is_id)?;
        self.text(fields.get("name"), "name", 60)?;
        self.fitting(fields.get("version"), "version", "a version such as 1.2.0 or 1.2.0-beta.1", is_version)?;
        self.text(fields.get("description"), "description", 300)?;
        self.https(fields.get("homepage"), "homepage")?;
        let is_script = match fields.get("runtime") {
            None => false,
            Some(runtime) if runtime == "native" => false,
            Some(runtime) if runtime == "bun" => true,
            runtime => return self.refuse("runtime", "native or bun", runtime),
        };
        self.provides(fields.get("provides"), schema)?;
        let mut clean = raw.clone();
        if let Some(asked) = fields.get("permissions") {
            clean["permissions"] = json!(self.permissions(asked)?);
        }
        if let Some(declared) = fields.get("settings") {
            settings::check(self, declared)?;
        }
        let provides = &raw["provides"];
        let asks_for_window = clean["permissions"].as_array().is_some_and(|all| all.iter().any(|one| one == "ui"));
        if provides.get("ui").is_some() && !asks_for_window {
            let expected = "a list holding ui: provides.ui loads code into Boite's window";
            return self.refuse("permissions", expected, fields.get("permissions"));
        }
        if schema == 1 || RUNNING.iter().any(|feature| provides.get(feature).is_some()) {
            let ending = if is_script { "(Boite adds .js)" } else { "(Boite adds .exe on Windows)" };
            let expected = format!("a file name of letters, digits, _ and -, no extension {ending}");
            self.fitting(fields.get("executable"), "executable", expected, is_program)?;
            if !self.is_dev || fields.contains_key("artifacts") {
                self.artifacts(fields.get("artifacts"), is_script)?;
            }
        } else if let Some(field) = ["executable", "artifacts", "runtime"].iter().find(|key| fields.contains_key(**key)) {
            let expected = format!(
                "absent: a plugin that provides only skills, a prompt, slash commands or an interface runs no \
                 executable (one of {} needs {field})",
                RUNNING.join(", ")
            );
            return self.refuse(field, expected, fields.get(*field));
        }
        if let Some(Value::Array(providers)) = clean.pointer_mut("/provides/accountPools/providers") {
            providers.retain(|provider| provider != RETIRED);
        }
        serde_json::from_value(clean).map_err(|error| self.refusal("(file)", "a manifest", &error.to_string()))
    }

    /// The manifest of a file.
    pub fn read(self, text: &str) -> Checked<Manifest> {
        let sized = |most: usize, of: &str| self.refusal("(file)", format!("at most {most} bytes{of}"), &bytes(text.len()));
        if text.len() > LARGEST {
            return Err(sized(LARGEST, ""));
        }
        let raw = serde_json::from_str::<Value>(text);
        let raw = raw.map_err(|error| self.refusal("(file)", "valid JSON", &error.to_string()))?;
        let manifest = Place { file: self.file, within: self.within, is_dev: self.is_dev }.manifest(&raw)?;
        if manifest.schema == 1 && text.len() > LARGEST_FIRST {
            return Err(sized(LARGEST_FIRST, " for schema 1"));
        }
        Ok(manifest)
    }
}

pub fn bytes(count: usize) -> String {
    format!("{count} bytes")
}

/// What is there, in a few words.
fn described(value: Option<&Value>) -> String {
    match value {
        None => "nothing".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Array(_)) => "an array".into(),
        Some(Value::Object(_)) => "an object".into(),
        Some(Value::String(text)) if text.chars().count() > 60 => {
            json!(format!("{}...", text.chars().take(60).collect::<String>())).to_string()
        }
        Some(text @ Value::String(_)) => text.to_string(),
        Some(Value::Bool(value)) => format!("boolean {value}"),
        Some(Value::Number(value)) => format!("number {value}"),
    }
}

/// Why something is not the address of a page that a plugin may name.
pub fn https(text: &str) -> Result<(), String> {
    let uri = text.parse::<hyper::Uri>().map_err(|_| "not a URL".to_string())?;
    match (uri.scheme_str(), uri.authority()) {
        (Some("https"), Some(place)) if place.as_str().contains('@') => Err("a URL carrying credentials".into()),
        (Some("https"), Some(place)) if place.host().is_empty() => Err("a URL with no host".into()),
        (Some("https"), Some(_)) => Ok(()),
        (Some(scheme), _) => Err(format!("a {scheme} URL")),
        _ => Err("not a URL".into()),
    }
}

pub fn is_id(text: &str) -> bool {
    text.len() <= 64
        && text.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        && !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('-')
}

/// Words joined by hyphens.
pub fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.split('-').all(|word| {
            !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn is_version(text: &str) -> bool {
    let (numbers, rest) = match text.find(['-', '+']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let numbers: Vec<_> = numbers.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        && rest.is_none_or(|rest| {
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        })
}

fn is_program(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Whether a path stays inside its folder.
fn is_inside(path: &str) -> bool {
    path.len() <= 200
        && path.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
