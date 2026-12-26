//! What the folder holds: a few files of instructions, then the skills and the plugins below a few others. They are read,
//! and nothing in there is ever run.

use crate::{
    error::{Error, Result, refuse},
    words,
};
use anyhow::{Context, bail, ensure};
use api::brain::{Entry, Kind};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The bytes of one file, the files, the folders, and how far below their catalog these are read.
const LARGEST: u64 = 64 * 1024;
const MOST: usize = 500;
const FOLDERS: usize = 2000;
const DEEPEST: usize = 6;
/// All that an agent is told of it, in bytes.
const LONGEST: usize = 128 * 1024;
const NAME: usize = 200;
const DESCRIPTION: usize = 2000;

pub const AGENTS: &str = "AGENTS.md";
/// With the only agent that reads it, when it is not for all.
pub const INSTRUCTIONS: [(&str, Option<&str>); 4] =
    [(AGENTS, None), (".agents/AGENTS.md", None), ("CLAUDE.md", Some("claude")), ("GEMINI.md", Some("antigravity"))];
const CATALOGS: [&str; 7] =
    ["skills", ".agents/skills", ".claude/skills", ".codex/skills", "plugins", ".claude/plugins", ".codex/plugins"];
const PLUGINS: [&str; 2] = [".claude-plugin/plugin.json", ".codex-plugin/plugin.json"];
const SKIPPED: [&str; 5] = [".git", "node_modules", ".secrets", ".claude-plugin", ".codex-plugin"];
const OUTSIDE: &str = "link points outside the brain folder";
/// A disk may tell the time in steps this long: what was written this soon before it was read can change once more and
/// look the same.
const COARSE: Duration = Duration::from_secs(2);

/// When a path was written and how long it is, if it is there.
type Stamp = Option<(SystemTime, u64)>;

pub struct Folder {
    pub root: PathBuf,
    /// The same without its links, to tell what is in it.
    real: PathBuf,
    /// Each file, with what it says below its heading.
    pub all: Vec<(Entry, String)>,
    pub problems: Vec<String>,
    seen: HashSet<PathBuf>,
    /// Every path that was looked at, before it was read. A folder is written when something in it comes, goes or gets
    /// another name.
    stamps: Vec<(PathBuf, Stamp)>,
    /// Whether these tell of every later change.
    is_settled: bool,
}

impl Folder {
    pub fn read(root: &str) -> Result<Self> {
        Self::read_at(root, SystemTime::now())
    }

    fn read_at(root: &str, now: SystemTime) -> Result<Self> {
        let real = match host::real(root) {
            Ok(real) if real.is_dir() => real,
            _ => refuse!(
                { "says": "brain-folder", "root": root },
                "{root}: the folder of your instructions cannot be read. Choose it again in the settings."
            ),
        };
        let coarse = now.checked_sub(COARSE);
        let mut folder = Self {
            root: root.into(),
            real,
            all: vec![],
            problems: vec![],
            seen: HashSet::new(),
            stamps: vec![],
            is_settled: true,
        };
        for (file, _) in INSTRUCTIONS {
            folder.add(Kind::Instructions, &folder.root.join(file));
        }
        for catalog in CATALOGS {
            folder.walk(&folder.root.join(catalog), 0);
        }
        if folder.is_full() {
            folder.problems.push(format!("Brain inventory reached {MOST} entries; some entries may be missing"));
        }
        let mut dates = folder.stamps.iter().filter_map(|(_, stamp)| Some(stamp.as_ref()?.0));
        folder.is_settled = dates.all(|date| Some(date) < coarse);
        Ok(folder)
    }

    /// Whether reading it again would say the same.
    pub fn is_current(&self) -> bool {
        self.is_settled && self.stamps.iter().all(|(path, before)| stamp(path) == *before)
    }

    /// What an agent is told of it, without the skills it finds by itself in `known`.
    pub fn told(&self, provider: &str, known: &HashSet<PathBuf>) -> Result<String> {
        let (mut blocks, mut skills) = (vec![], vec![]);
        for (entry, text) in &self.all {
            let whose = INSTRUCTIONS.iter().find(|(file, _)| *file == entry.path).and_then(|(_, whose)| *whose);
            match entry.kind {
                Kind::Instructions if whose.is_none_or(|whose| whose == provider) => {
                    // Or the agent would work without a rule, and nobody would know.
                    if let Some(error) = &entry.error {
                        return Err(Error::Refused(error.clone()));
                    }
                    blocks.push(format!("Instructions from {}:\n{text}", entry.path));
                }
                Kind::Skill if entry.error.is_none() && entry.disable_model_invocation != Some(true) => {
                    let file = self.root.join(&entry.path);
                    // A write waits for this: the system is asked for no path that says nothing.
                    if known.is_empty() || !host::real(&file).is_ok_and(|file| known.contains(&file)) {
                        skills.push(format!("{}: {}\nFile: {}", entry.name, entry.description, file.display()));
                    }
                }
                _ => {}
            }
        }
        if !skills.is_empty() {
            let skills = skills.join("\n");
            blocks.push(format!("Available skills. Read the named SKILL.md before using a skill.\n{skills}"));
        }
        if blocks.is_empty() {
            return Ok(String::new());
        }
        let text = format!(
            "\nShared agent brain: {}. The instructions below apply to every turn of this session. Project \
             instructions still apply.\n\n{}\n",
            self.root.display(),
            blocks.join("\n\n")
        );
        if text.len() > LONGEST {
            refuse!("Brain instructions and skill catalog exceed {LONGEST} bytes; reduce the entry files or catalog");
        }
        Ok(text)
    }

    /// Where its skills are, by the name of their folder.
    pub fn skills(&self) -> BTreeMap<String, PathBuf> {
        let mut skills = BTreeMap::new();
        for (entry, _) in self.all.iter().filter(|(entry, _)| entry.kind == Kind::Skill && entry.error.is_none()) {
            let folder = self.root.join(&entry.path).parent().map(Path::to_path_buf).unwrap_or_default();
            skills.entry(name(&folder)).or_insert(folder);
        }
        skills
    }

    /// The skills that only a person calls.
    pub fn called(&self) -> impl Iterator<Item = &(Entry, String)> {
        self.all.iter().filter(|(entry, _)| entry.error.is_none() && entry.disable_model_invocation == Some(true))
    }

    fn is_full(&self) -> bool {
        self.all.len() >= MOST || self.seen.len() >= FOLDERS
    }

    fn walk(&mut self, folder: &Path, depth: usize) {
        self.stamps.push((folder.into(), stamp(folder)));
        let Ok(real) = host::real(folder) else { return };
        if !real.starts_with(&self.real) {
            return self.problems.push(format!("{}: {OUTSIDE}", folder.display()));
        }
        if self.is_full() || !real.is_dir() || !self.seen.insert(real) {
            return;
        }
        for file in PLUGINS {
            self.add(Kind::Plugin, &folder.join(file));
        }
        // What is below a skill is its own: its scripts, its examples.
        if self.add(Kind::Skill, &folder.join("SKILL.md")) {
            return;
        }
        let inside = match fs::read_dir(folder) {
            Ok(inside) => inside.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_file())),
            Err(error) => return self.problems.push(format!("{}: {error}", folder.display())),
        };
        let mut inside: Vec<_> = inside.map(|entry| entry.path()).collect();
        inside.retain(|folder| !SKIPPED.contains(&&*name(folder)));
        inside.sort();
        if depth == DEEPEST && !inside.is_empty() {
            return self.problems.push(format!("{}: inventory depth limit reached", folder.display()));
        }
        inside.iter().for_each(|folder| self.walk(folder, depth + 1));
    }

    /// Whether there is such a file. One that cannot be read says why.
    fn add(&mut self, kind: Kind, file: &Path) -> bool {
        self.stamps.push((file.into(), stamp(file)));
        if fs::symlink_metadata(file).is_err() {
            return false;
        }
        let path = file.strip_prefix(&self.root).unwrap_or(file).to_string_lossy().replace('\\', "/");
        let named = if kind == Kind::Skill { file.parent().unwrap_or(file) } else { file };
        let mut entry = Entry {
            kind,
            name: name(named),
            description: String::new(),
            error: None,
            disable_model_invocation: None,
            path,
        };
        let text = self.text(file).and_then(|text| describe(&mut entry, text)).unwrap_or_else(|error| {
            entry.error = Some(format!("{}: {error}", entry.path));
            String::new()
        });
        self.all.push((entry, text));
        true
    }

    fn text(&self, file: &Path) -> anyhow::Result<String> {
        let real = host::real(file)?;
        ensure!(real.starts_with(&self.real), OUTSIDE);
        let about = fs::metadata(&real)?;
        ensure!(about.is_file() && about.len() <= LARGEST, "expected a file of at most {LARGEST} bytes");
        Ok(String::from_utf8_lossy(&fs::read(&real)?).into_owned())
    }
}

fn stamp(path: &Path) -> Stamp {
    let about = fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Reads what a file says of itself, and gives the rest of it.
fn describe(entry: &mut Entry, text: String) -> anyhow::Result<String> {
    let (values, body) = match entry.kind {
        Kind::Instructions => return Ok(text),
        Kind::Plugin => {
            let about: Value = serde_json::from_str(&text)?;
            let value = |name: &str| Some((name.to_string(), about[name].as_str()?.to_string()));
            (["name", "description"].iter().filter_map(|name| value(name)).collect(), "")
        }
        Kind::Skill => heading(&text).context("expected YAML frontmatter with name and description")?,
    };
    let value = |name: &str| values.get(name).map(|value| plain(value)).filter(|value| !value.trim().is_empty());
    let named = value("name").context("name must be a nonempty string")?;
    let (named, description) = (named.trim(), value("description"));
    ensure!(entry.kind == Kind::Plugin || description.is_some(), "description must be a nonempty string");
    // Between quotes it would be a text.
    entry.disable_model_invocation = match values.get("disable-model-invocation").map(|value| value.trim()) {
        None | Some("") => None,
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(_) => bail!("disable-model-invocation must be a boolean"),
    };
    let named = if entry.disable_model_invocation == Some(true) { named.trim_start_matches('/') } else { named };
    if entry.disable_model_invocation == Some(true) && (named.is_empty() || named.contains(char::is_whitespace)) {
        bail!("manual skill name must be a nonempty command token without whitespace");
    }
    entry.name = words::start(named, NAME);
    entry.description = words::start(description.unwrap_or_default().trim(), DESCRIPTION);
    Ok(body.into())
}

/// The `name: value` lines between the two `---` at the top of a text, as they are written, and what follows them.
fn heading(text: &str) -> Option<(BTreeMap<String, String>, &str)> {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let mut at = first.len();
    let mut values = BTreeMap::<String, String>::new();
    let mut last = String::new();
    for line in lines {
        at += line.len();
        if line.trim_end() == "---" {
            return Some((values, &text[at..]));
        }
        match line.split_once(':').filter(|_| !line.starts_with([' ', '\t', '#', '-'])) {
            Some((name, value)) => {
                last = name.trim().into();
                values.insert(last.clone(), value.trim().into());
            }
            None if line.trim().is_empty() => {}
            None => values.entry(last.clone()).or_default().extend([" ", line.trim()]),
        }
    }
    None
}

/// A text in one of the few ways that YAML has to write one, on one line.
fn plain(value: &str) -> String {
    let value = value.trim();
    let is_quoted = |quote| value.len() > 1 && value.starts_with(quote) && value.ends_with(quote);
    if is_quoted('"') {
        return serde_json::from_str(value).unwrap_or_else(|_| value[1..value.len() - 1].into());
    }
    if is_quoted('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    // `>-` and its like announce a text of several lines.
    let (first, rest) = value.split_once(' ').unwrap_or((value, ""));
    let is_mark = first.starts_with(['>', '|']) && first[1..].chars().all(|mark| "+-123456789".contains(mark));
    if is_mark { rest.trim() } else { value }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of a test, in which it writes.
    struct Own(PathBuf);

    impl Own {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("boite-brain-{name}-{}", std::process::id())))
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// As it is read an hour from now, when nothing in it is new.
        fn later(&self) -> Folder {
            Folder::read_at(self.0.to_str().unwrap(), SystemTime::now() + Duration::from_secs(3600)).unwrap()
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn a_folder_is_read_again_when_something_in_it_changed() {
        let own = Own::new("changes");
        own.write("AGENTS.md", "Be kind.");
        own.write("skills/one/SKILL.md", "---\nname: one\ndescription: First\n---\n");
        let now = Folder::read(own.0.to_str().unwrap()).unwrap();
        assert!(!now.is_current(), "it may change in the same tick");
        let before = own.later();
        assert!(before.is_current() && before.all.len() == 2);
        for (change, path) in [("another text", "AGENTS.md"), ("a new skill", "skills/two/SKILL.md"), ("", "GEMINI.md")]
        {
            let before = own.later();
            own.write(path, change);
            assert!(!before.is_current(), "{path}");
        }
        let before = own.later();
        fs::remove_dir_all(own.0.join("skills/one")).unwrap();
        assert!(!before.is_current());
    }

    #[test]
    fn an_agent_is_told_what_it_does_not_know() {
        let own = Own::new("told");
        fs::create_dir_all(&own.0).unwrap();
        let nobody = HashSet::new();
        assert_eq!(own.later().told("codex", &nobody).unwrap(), "", "an empty folder says nothing");
        for name in ["one", "two"] {
            own.write(
                &format!("skills/{name}/SKILL.md"),
                &format!("---\nname: {name}\ndescription: It is {name}\n---\n"),
            );
        }
        // Claude Code lists by itself what its own folder leads to.
        let listed = HashSet::from([host::real(own.0.join("skills/one/SKILL.md")).unwrap()]);
        let said = own.later().told("claude", &listed).unwrap();
        assert!(said.contains("two: It is two") && !said.contains("one: It is one"), "{said}");
        assert!(own.later().told("codex", &nobody).unwrap().contains("one: It is one"));
        for skill in 0..80 {
            let text = format!("---\nname: s{skill}\ndescription: {}\n---\n", "d".repeat(DESCRIPTION));
            own.write(&format!("skills/s{skill}/SKILL.md"), &text);
        }
        let refusal = own.later().told("codex", &nobody).unwrap_err().problem().message;
        assert!(refusal.contains("exceed 131072 bytes"), "{refusal}");
    }

    #[test]
    fn a_heading_is_read_as_people_write_it() {
        for (written, expected) in [
            ("description: Use it: often", Some("Use it: often")),
            ("description: \"Say \\\"no\\\" # twice\"", Some("Say \"no\" # twice")),
            ("description: 'It''s here'", Some("It's here")),
            ("description: >-\n  One line\n  and: another\nother: x", Some("One line and: another")),
            ("description: |\r\n  One\r\n\r\n  two\r", Some("One two")),
            ("tools:\n- a: b\n- c", None),
        ] {
            let text = format!("---\nname: x\n{written}\n---\nThe rest\n---\n");
            let (values, body) = heading(&text).unwrap();
            assert_eq!(values.get("description").map(|text| plain(text)).as_deref(), expected, "{written}");
            assert_eq!((&*values["name"], body), ("x", "The rest\n---\n"));
        }
        for none in ["", "# A title\n---\n", "---\nname: x\n"] {
            assert!(heading(none).is_none(), "{none}");
        }
    }
}
