//! The model pi starts on in a folder, as its settings tell before it runs. They are read as pi 1.6.1 reads them, and
//! where only pi can tell, nothing is said.

use agents::pi::{args, models::vendor};
use api::providers::Model;
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path};

/// What tells which model a new conversation takes.
pub struct Settings {
    /// The arguments name a model: it is that one, whatever the settings say.
    pub is_named: bool,
    /// Who serves the model that was chosen last, and its name there.
    chosen: Option<(String, String)>,
    /// The models it is to keep to, as patterns.
    scope: Vec<Value>,
}

/// What the arguments of its profile decide. The last of each wins.
#[derive(Default)]
struct Asked {
    scope: Option<Vec<Value>>,
    trust: Option<bool>,
    is_named: bool,
    extends: bool,
    finds_none: bool,
}

impl Asked {
    fn read(all: &[String]) -> Self {
        let mut asked = Self::default();
        for group in args::split(all) {
            match (&*group[0], group.get(1)) {
                ("--", _) => break,
                ("--models", Some(scope)) => {
                    let patterns = scope.split(',').map(str::trim).filter(|pattern| !pattern.is_empty());
                    asked.scope = Some(patterns.map(Value::from).collect());
                }
                ("--model", Some(_)) => asked.is_named = true,
                ("--extension" | "-e", Some(_)) => asked.extends = true,
                ("--no-extensions" | "-ne", _) => asked.finds_none = true,
                ("--approve" | "-a", _) => asked.trust = Some(true),
                ("--no-approve" | "-na", _) => asked.trust = Some(false),
                _ => {}
            }
        }
        asked
    }
}

impl Settings {
    /// Those of a folder, for a pi that keeps its own in `agent`. `None` where it starts with an extension: one can
    /// bring any model, and change what another takes.
    pub fn read(args: &[String], agent: &Path, folder: &Path) -> Option<Self> {
        let asked = Asked::read(args);
        let own = folder.join(".pi");
        let extends = |settings: &Value, folder: &Path| {
            let named = ["extensions", "packages"].iter().filter_map(|kind| settings[*kind].as_array());
            let found = fs::read_dir(folder.join("extensions")).is_ok_and(|mut found| found.next().is_some());
            !asked.finds_none && (found || named.into_iter().any(|named| !named.is_empty()))
        };
        let person = json(&agent.join("settings.json"));
        if asked.extends || extends(&person, agent) {
            return None;
        }
        let is_trusted = asked.trust.unwrap_or_else(|| trusts(agent, folder, &person));
        let here = if is_trusted { json(&own.join("settings.json")) } else { Value::Null };
        if is_trusted && extends(&here, &own) {
            return None;
        }
        let told = |key: &str| here.get(key).unwrap_or(&person[key]);
        let word = |key: &str| told(key).as_str().filter(|word| !word.is_empty()).map(String::from);
        Some(Self {
            is_named: asked.is_named,
            chosen: word("defaultProvider").zip(word("defaultModel")),
            scope: asked.scope.unwrap_or_else(|| told("enabledModels").as_array().cloned().unwrap_or_default()),
        })
    }

    /// Whether they leave the choice to pi.
    pub fn say_nothing(&self) -> bool {
        self.chosen.is_none() && self.scope.is_empty()
    }

    /// The row of the list that a new conversation starts on: that of pi's own choice where they say nothing.
    pub fn start<'a>(&self, listed: &'a [Model]) -> Option<&'a Model> {
        let (own, listed): (Vec<_>, Vec<_>) = listed.iter().partition(|model| model.id == "default");
        if self.say_nothing() {
            return own.first().copied();
        }
        let rows = with_hidden(listed.into_iter().map(Row::of).collect::<Option<Vec<_>>>()?);
        let is_chosen = |row: &&Row| {
            self.chosen.as_ref().is_some_and(|(vendor, id)| row.vendor == *vendor && row.is_called(&id.to_lowercase()))
        };
        let chosen = rows.iter().find(is_chosen).and_then(|row| row.model);
        if self.scope.is_empty() {
            return chosen;
        }
        let scope = self.scope.iter().map(|pattern| scoped(pattern.as_str()?, &rows)).collect::<Option<Vec<_>>>()?;
        let is_held = |chosen: &&Model| scope.iter().any(|held| held.id == chosen.id);
        chosen.filter(is_held).or(scope.first().copied())
    }
}

/// A model as pi holds it, in small letters where it does not tell them apart.
struct Row<'a> {
    vendor: String,
    id: String,
    name: String,
    /// `None` for one that the list hides behind another of the same name.
    model: Option<&'a Model>,
}

impl<'a> Row<'a> {
    fn of(model: &'a Model) -> Option<Self> {
        let vendor = vendor(model)?;
        let (_, name) = model.name.split_at_checked(vendor.len() + " / ".len())?;
        let id = model.id[vendor.len() + 1..].to_lowercase();
        Some(Self { vendor: vendor.into(), id, name: name.to_lowercase(), model: Some(model) })
    }

    fn is_called(&self, id: &str) -> bool {
        self.id == id
    }

    fn has(&self, part: &str) -> bool {
        self.id.contains(part) || self.name.contains(part)
    }
}

/// The list has one of two models whose names read alike: behind `gateway/team` + `base`, `gateway` can have had a
/// `team/base`, which pi still knows.
fn with_hidden(mut rows: Vec<Row>) -> Vec<Row> {
    let splits = |row: &Row| {
        let ends = row.vendor.match_indices('/').map(|(at, _)| at).collect::<Vec<_>>();
        ends.into_iter()
            .map(|at| (row.vendor[..at].to_string(), format!("{}/{}", &row.vendor[at + 1..], row.id)))
            .collect::<Vec<_>>()
    };
    let hidden: Vec<_> = rows.iter().flat_map(splits).collect();
    for (vendor, id) in hidden {
        if !rows.iter().any(|row| row.vendor == vendor && row.id == id) {
            rows.push(Row { vendor, id, name: String::new(), model: None });
        }
    }
    rows
}

/// The one model that pi takes a pattern of its scope for. Not a glob or a part of a name: which of several is its own
/// affair.
fn scoped<'a>(pattern: &str, rows: &[Row<'a>]) -> Option<&'a Model> {
    if pattern.contains(['*', '?', '[']) {
        return None;
    }
    let whole = pattern.trim().to_lowercase();
    let mut text = &*whole;
    loop {
        match called(text, rows) {
            Called::One(model) => return Some(model),
            Called::Several => return None,
            // It drops the level at the end only once nothing has it in its name, and that of a hidden one is not known.
            Called::None if rows.iter().any(|row| row.has(text) || row.model.is_none()) => return None,
            Called::None => text = text.rsplit_once(':')?.0,
        }
    }
}

enum Called<'a> {
    One(&'a Model),
    /// Only pi can tell which.
    Several,
    None,
}

/// The model of a whole name: with who serves it, the longest that fits, or alone where only one has it.
fn called<'a>(text: &str, rows: &[Row<'a>]) -> Called<'a> {
    let after = |vendor: &str| text.strip_prefix(&vendor.to_lowercase())?.strip_prefix('/').filter(|id| !id.is_empty());
    let served = rows.iter().filter_map(|row| Some((&row.vendor, after(&row.vendor)?)));
    let alone: Vec<_> = rows.iter().filter(|row| row.is_called(text)).collect();
    if let Some((vendor, id)) = served.max_by_key(|(vendor, _)| vendor.len()) {
        let own = || rows.iter().filter(|row| row.vendor == *vendor);
        if let Some(row) = own().find(|row| row.is_called(id)).or_else(|| own().find(|row| row.is_called(text))) {
            return row.model.map_or(Called::Several, Called::One);
        }
        if own().any(|row| row.has(id)) {
            return Called::Several;
        }
    }
    match alone.first() {
        None => Called::None,
        Some(first) if alone.iter().all(|row| row.vendor == first.vendor) => {
            first.model.map_or(Called::Several, Called::One)
        }
        Some(_) => Called::Several,
    }
}

/// Whether pi heeds what a folder says: as was decided for it or the nearest one around it, or for all.
fn trusts(agent: &Path, folder: &Path, person: &Value) -> bool {
    let as_named = |path: &str| if cfg!(windows) { path.to_lowercase() } else { path.into() };
    let told = json(&agent.join("trust.json"));
    let told: HashMap<String, bool> = told
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(path, told)| Some((as_named(path), told.as_bool()?)))
        .collect();
    let real = host::real(folder).unwrap_or_else(|_| folder.into());
    let nearest = real.ancestors().find_map(|folder| told.get(&as_named(&folder.to_string_lossy())).copied());
    nearest.unwrap_or_else(|| person["defaultProjectTrust"] == "always")
}

/// What a file of pi says, or nothing.
fn json(file: &Path) -> Value {
    let text = fs::read_to_string(file).unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{env, path::PathBuf};

    /// A folder that pi starts in, with what the person set up for pi beside it.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let root = env::temp_dir().join(format!("boite-pi-{name}-{}", std::process::id()));
            fs::create_dir_all(root.join("agent/extensions")).unwrap();
            fs::create_dir_all(root.join("here/.pi/extensions")).unwrap();
            Self(host::real(root).unwrap())
        }

        fn has(&self, file: &str, what: Value) {
            fs::write(self.0.join(file), what.to_string()).unwrap();
        }

        /// The id of what a new conversation starts on, for a pi with these arguments, among models that serve this.
        fn starts(&self, args: &str, models: &[&str]) -> Option<String> {
            let args: Vec<_> = args.split_whitespace().map(String::from).collect();
            let own = Model { id: "default".into(), name: "pi default".into(), ..Model::default() };
            let listed = models.iter().map(|model| {
                let (vendor, id) = model.split_once(' ').unwrap();
                let shown = vendor[..1].to_uppercase() + &vendor[1..];
                Model { id: format!("{vendor}/{id}"), name: format!("{shown} / The {id}"), ..Model::default() }
            });
            let listed: Vec<_> = [own].into_iter().chain(listed).collect();
            let settings = Settings::read(&args, &self.0.join("agent"), &self.0.join("here"))?;
            settings.start(&listed).map(|model| model.id.clone())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_has_a_word_on_the_model_once_it_is_trusted() {
        let place = Place::new("trust");
        let models = ["a plain", "b smart"];
        let on = |args: &str| place.starts(args, &models);
        assert_eq!(on("").as_deref(), Some("default"), "nothing names one");
        place.has("here/.pi/settings.json", json!({ "defaultProvider": "b", "defaultModel": "smart" }));
        assert_eq!(on("").as_deref(), Some("default"));
        assert_eq!(on("--approve --name --no-approve").as_deref(), Some("b/smart"), "that is the name");
        place.has("agent/settings.json", json!({ "defaultProjectTrust": "always", "enabledModels": ["a/plain:high"] }));
        assert_eq!(
            on("").as_deref(),
            Some("a/plain"),
            "the scope of the person does not have the choice of the folder"
        );
        assert_eq!(on("--models ,").as_deref(), Some("b/smart"), "no scope at all");
        assert_eq!(on("--models a/plain,b/smart").as_deref(), Some("b/smart"));
        // The nearest word counts.
        place.has(
            "agent/trust.json",
            json!({ place.0.to_str().unwrap(): true, place.0.join("here").to_str().unwrap(): false }),
        );
        place.has("agent/settings.json", json!({ "defaultProvider": "a", "defaultModel": "plain" }));
        assert_eq!(on("").as_deref(), Some("a/plain"));
        assert_eq!(on("-a").as_deref(), Some("b/smart"));
        assert_eq!(place.starts("", &["b smart"]), None, "pi has no such model, as far as Boite knows");
    }

    #[test]
    fn an_extension_can_change_any_model() {
        let place = Place::new("extensions");
        let on = |args: &str| place.starts(args, &["a plain"]).is_some();
        assert!(on("") && !on("-e vision.ts") && !on("-ne -e vision.ts"));
        place.has("here/.pi/extensions/vision.ts", json!({}));
        assert!(on("") && !on("--approve") && on("--approve --no-extensions"));
        place.has("agent/settings.json", json!({ "packages": ["npm:vision"] }));
        assert!(!on("") && on("-ne"));
        place.has("agent/settings.json", json!({ "packages": [] }));
        assert!(on(""));
        place.has("agent/extensions/trust.ts", json!({}));
        assert!(!on("--no-approve"));
    }

    #[test]
    fn a_pattern_is_a_model_only_where_pi_has_no_choice() {
        let place = Place::new("scope");
        let on = |scope: &str, models: &[&str]| place.starts(&format!("--models {scope}"), models);
        let models = ["a plain", "b smart", "b smart:high", "c/team base", "d plain:low-cost"];
        for (scope, model) in [
            ("b/smart:high", Some("b/smart:high")),
            ("SMART:high", Some("b/smart:high")),
            ("b/smart:max", None),
            ("c/team/base", Some("c/team/base")),
            ("base", Some("c/team/base")),
            ("team/base", None),
            ("a/plain", Some("a/plain")),
            ("plain:low", None),
            ("sma", None),
            ("a/*", None),
            ("default", None),
        ] {
            assert_eq!(on(scope, &models).as_deref(), model, "{scope}");
        }
        assert_eq!(on("plain:low", &["a plain"]).as_deref(), Some("a/plain"), "less its level");
        assert_eq!(on("plain:low", &["a plain", "c/team base"]), None, "the name of `c` + `team/base` is not known");
        assert_eq!(on("plain", &["a plain", "b plain"]), None);
    }
}
