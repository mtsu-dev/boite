//! What OpenCode leaves out of a conversation that starts without all it has. Only its variables say so: every file of
//! the person stays as it is.
//!
//! It adds up its own folder, the file and the folder that two variables name, the files on the way from the top of the
//! repository to the folder, and last the inline configuration. A server of any of them goes off by its name, and a tool
//! by a rule that comes after every other: the last one that fits wins, and an agent has rules of its own.

use super::configure;
use agents::{Env, opencode::config};
use api::context::ContextMode;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

const PERMISSION: &str = "OPENCODE_PERMISSION";
const OWN_FILES: [&str; 3] = ["config.json", "opencode.json", "opencode.jsonc"];
const FILES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
/// What the first version asks a permission for. It asks the one to edit for `write` and `apply_patch`.
const TOOLS: [&str; 15] = [
    "bash",
    "read",
    "edit",
    "glob",
    "grep",
    "list",
    "task",
    "webfetch",
    "websearch",
    "codesearch",
    "todowrite",
    "todoread",
    "skill",
    "lsp",
    "question",
];

type Config = Map<String, Value>;

/// The variables of a process in a folder: what it is given comes before what this one has.
struct Vars<'a>(&'a Env, &'a Path);

impl Vars<'_> {
    fn text(&self, name: &str) -> Option<String> {
        let own = self.0.iter().rev().find(|(known, _)| known == name).map(|(_, own)| own.clone());
        own.unwrap_or_else(|| env::var(name).ok()).filter(|text| !text.is_empty())
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        Some(self.1.join(self.text(name)?))
    }

    fn home(&self) -> PathBuf {
        self.path("HOME").or_else(env::home_dir).unwrap_or_default()
    }

    fn own_folder(&self) -> PathBuf {
        self.path("XDG_CONFIG_HOME").unwrap_or_else(|| self.home().join(".config")).join("opencode")
    }
}

/// Where OpenCode has its own configuration, with these variables and in this folder.
pub fn own_folder(env: &Env, cwd: &Path) -> PathBuf {
    Vars(env, cwd).own_folder()
}

/// Has OpenCode leave out all that a context does not keep.
pub fn leave_out(is_second: bool, context: &ContextMode, env: &mut Env, cwd: &Path) {
    let read = Read::all(&Vars(env, cwd));
    let permission = Vars(env, cwd).text(PERMISSION);
    let mut set = |name: &str| env.push((name.into(), Some("1".into())));
    if !context.instructions {
        ["OPENCODE_DISABLE_CLAUDE_CODE", "OPENCODE_DISABLE_EXTERNAL_SKILLS"].into_iter().for_each(&mut set);
    }
    if !context.hooks && !is_second {
        ["OPENCODE_PURE", "OPENCODE_DISABLE_DEFAULT_PLUGINS"].into_iter().for_each(&mut set);
    }
    let servers = if context.mcp { BTreeMap::new() } else { read.servers(is_second) };
    // The second version sends the model a tool that it denies.
    let tools = context.tools.as_ref().filter(|_| !is_second);
    let denied = tools.map(|kept| read.denies(kept, permission.as_deref())).unwrap_or_default();
    let agents = if denied.is_empty() { BTreeMap::new() } else { read.agents() };
    if (context.hooks || !is_second) && servers.is_empty() && denied.is_empty() {
        return;
    }
    configure(env, |config| {
        if !context.hooks && is_second {
            // Its own providers and tools are plugins too.
            config.insert("plugins".into(), json!(["-*", "opencode.*"]));
        }
        if !servers.is_empty() {
            let mcp = config::section(config, "mcp");
            let place = if is_second { config::section(mcp, "servers") } else { mcp };
            for (name, known) in servers {
                let server = config::section(place, &name);
                if is_second {
                    // It drops one that it is told nothing else of.
                    known.into_iter().for_each(|(field, value)| _ = server.entry(field).or_insert(value));
                    server.insert("disabled".into(), json!(true));
                } else {
                    server.insert("enabled".into(), json!(false));
                }
            }
        }
        if !denied.is_empty() {
            deny(config, &denied);
        }
        for (name, own) in agents {
            let agent = config::section(config::section(config, "agent"), &name);
            if let Some(Value::String(action)) = own {
                config::section(agent, "permission").entry("*").or_insert(json!(action));
            }
            deny(agent, &denied);
        }
    });
    if let Some(Ok(own)) = permission.filter(|_| !denied.is_empty()).map(|own| serde_json::from_str::<Value>(&own)) {
        let mut all = Config::from_iter([("permission".into(), own)]);
        deny(&mut all, &denied);
        env.push((PERMISSION.into(), Some(all["permission"].to_string())));
    }
}

/// Adds the rules that deny to the permissions of a configuration. One action alone is the rule of every tool.
fn deny(config: &mut Config, denied: &Config) {
    if let Some(Value::String(action)) = config.get("permission") {
        let all = json!({ "*": action });
        config.insert("permission".into(), all);
    }
    config::section(config, "permission").extend(denied.clone());
}

/// All the configurations that OpenCode reads, the weakest first.
struct Read {
    configs: Vec<Config>,
    texts: Vec<String>,
    /// The agents that are files of their own.
    agents: Vec<String>,
}

impl Read {
    fn all(vars: &Vars) -> Self {
        let (home, own) = (vars.home(), vars.own_folder());
        // From the top of the repository, or of the disk, down to the folder.
        let mut way: Vec<_> = vars.1.ancestors().collect();
        way.truncate(way.iter().position(|at| at.join(".git").exists()).map_or(way.len(), |top| top + 1));
        way.reverse();
        let mut folders: Vec<_> = way.iter().map(|at| at.join(".opencode")).collect();
        folders.push(home.join(".opencode"));
        folders.extend(vars.path("OPENCODE_CONFIG_DIR"));
        let mut seen = BTreeSet::from([own.clone()]);
        folders.retain(|folder| folder.is_dir() && seen.insert(folder.clone()));

        let within = |folders: &[PathBuf]| {
            folders.iter().flat_map(|folder| FILES.map(|name| folder.join(name))).collect::<Vec<_>>()
        };
        let mut files = OWN_FILES.map(|name| own.join(name)).to_vec();
        files.extend(vars.path("OPENCODE_CONFIG"));
        files.extend(within(&way.iter().map(|at| at.to_path_buf()).collect::<Vec<_>>()));
        files.extend(within(&folders));

        let mut read = Self { configs: vec![], texts: vec![], agents: vec![] };
        for file in files {
            if let Ok(text) = fs::read_to_string(&file) {
                read.add(text, file.parent().unwrap_or(&file));
            }
        }
        read.add(vars.text(config::INLINE).unwrap_or_default(), vars.1);
        for folder in [own].iter().chain(&folders) {
            read.agents_in(folder);
        }
        read
    }

    fn add(&mut self, text: String, at: &Path) {
        if let Some(config) = config::read(Some(&text)) {
            let mut config = Value::Object(config);
            whole_paths(&mut config, at);
            self.configs.extend(config.as_object().cloned());
        }
        self.texts.push(text);
    }

    /// A definition of a server is written again somewhere else, where the files it names are not beside it.
    fn servers(&self, is_second: bool) -> BTreeMap<String, Config> {
        let mut servers = BTreeMap::<_, Config>::new();
        for config in &self.configs {
            let all = config.get("mcp").map(|mcp| if is_second { &mcp["servers"] } else { mcp });
            for (name, server) in all.and_then(Value::as_object).into_iter().flatten() {
                servers.entry(name.clone()).or_default().extend(server.as_object().cloned().unwrap_or_default());
            }
        }
        servers
    }

    /// A rule for each permission whose tools are all left out, under a name that is nowhere yet: one that is keeps the
    /// place it has.
    fn denies(&self, kept: &[String], permission: Option<&str>) -> Config {
        let asks_to_edit = |tool: &String| ["edit", "write", "apply_patch"].contains(&tool.as_str());
        let is_kept = |tool: &str| kept.iter().any(|own| own == tool || tool == "edit" && asks_to_edit(own));
        let is_used =
            |rule: &str| self.texts.iter().map(|text| &**text).chain(permission).any(|text| text.contains(rule));
        let rule = |tool: &str| {
            let mut rule = format!("{tool}*");
            while is_used(&rule) {
                rule.push('*');
            }
            (rule, json!("deny"))
        };
        TOOLS.into_iter().filter(|tool| !is_kept(tool)).map(rule).collect()
    }

    /// Every agent with a name, and the last permission that a configuration gives it.
    fn agents(&self) -> BTreeMap<String, Option<Value>> {
        let mut agents: BTreeMap<_, _> = self.agents.iter().map(|name| (name.clone(), None)).collect();
        for config in &self.configs {
            for section in ["mode", "agent"].iter().filter_map(|name| config.get(*name)?.as_object()) {
                for (name, agent) in section {
                    let known = agents.entry(name.clone()).or_default();
                    *known = agent.get("permission").cloned().or(known.take());
                }
            }
        }
        agents
    }

    fn agents_in(&mut self, folder: &Path) {
        for (kind, is_deep) in [("agent", true), ("agents", true), ("mode", false), ("modes", false)] {
            let kind = folder.join(kind);
            for file in files_in(&kind, is_deep) {
                let Ok(name) = file.strip_prefix(&kind) else { continue };
                if name.extension().is_some_and(|kind| kind == "md") {
                    self.agents.push(name.with_extension("").to_string_lossy().replace('\\', "/"));
                    self.texts.extend(fs::read_to_string(&file).ok());
                }
            }
        }
    }
}

/// The files of a folder, and those of every folder within if it `is_deep`. A link to a folder is none.
fn files_in(folder: &Path, is_deep: bool) -> Vec<PathBuf> {
    let (mut files, mut left) = (vec![], vec![folder.to_path_buf()]);
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && is_deep => left.push(entry.path()),
                Ok(kind) if !kind.is_dir() => files.push(entry.path()),
                Ok(_) | Err(_) => {}
            }
        }
    }
    files
}

/// Makes each `{file:...}` of a configuration say where its file is from anywhere.
fn whole_paths(value: &mut Value, at: &Path) {
    const OPEN: &str = "{file:";
    match value {
        Value::String(text) if text.contains(OPEN) => {
            let mut parts = text.split(OPEN);
            let mut whole = parts.next().unwrap_or_default().to_string();
            for part in parts {
                let (path, rest) = part.split_once('}').unwrap_or((part, ""));
                let path =
                    if path.starts_with("~/") { path.into() } else { at.join(path).to_string_lossy().into_owned() };
                whole += &format!("{OPEN}{}}}{rest}", path.replace('\\', "/"));
            }
            *text = whole;
        }
        Value::Array(all) => all.iter_mut().for_each(|value| whole_paths(value, at)),
        Value::Object(all) => all.values_mut().for_each(|value| whole_paths(value, at)),
        Value::String(_) | Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    fn write(file: PathBuf, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn context(kept: bool, tools: Option<&[&str]>) -> ContextMode {
        ContextMode {
            label: "custom".into(),
            instructions: kept,
            guides: true,
            mcp: kept,
            hooks: kept,
            tools: tools.map(|tools| tools.iter().map(|tool| tool.to_string()).collect()),
            rules: None,
            partly: vec![],
        }
    }

    fn own(env: &Env, name: &str) -> Option<String> {
        env.iter().rev().find(|(known, _)| known == name)?.1.clone()
    }

    fn inline(env: &Env) -> Value {
        serde_json::from_str(&own(env, config::INLINE).unwrap()).unwrap()
    }

    /// The folder of a person, with a project that is a repository.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> (Self, PathBuf, Env) {
            let home = env::temp_dir().join(format!("boite-leaves-{}-{name}", process::id()));
            let project = home.join("project");
            fs::create_dir_all(project.join(".git")).unwrap();
            let text = |path: &Path| Some(path.to_string_lossy().into_owned());
            let env = [("HOME", text(&home)), ("XDG_CONFIG_HOME", text(&home.join("own")))];
            (Self(home), project, env.map(|(name, own)| (name.into(), own)).into())
        }

        fn at(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_first_version_turns_off_what_any_of_its_files_names() {
        let (home, project, mut env) = Home::new("first");
        let at = |path: &str| home.at(path);
        let server = |name: &str| format!(r#"{{ "mcp": {{ "{name}": {{ "command": ["{name}"] }} }} }}"#);
        write(
            at("own/opencode/opencode.jsonc"),
            r#"{ // mine
            "permission": { "webfetch*": "allow" }, "mcp": { "global": { "command": ["g"] }, } }"#,
        );
        write(at(".opencode/opencode.json"), r#"{ "agent": { "rev": { "permission": "allow" } } }"#);
        write(at("opencode.json"), &server("outside"));
        write(at("extra.json"), &server("file"));
        write(at("more/opencode.json"), &server("folder"));
        write(project.join("opencode.json"), &server("top"));
        write(project.join(".opencode/opencode.json"), &server("dotted"));
        write(project.join(".opencode/agents/review/strict.md"), "Review.");
        env.extend([
            ("OPENCODE_CONFIG".into(), Some(at("extra.json").to_string_lossy().into())),
            ("OPENCODE_CONFIG_DIR".into(), Some(at("more").to_string_lossy().into())),
            (config::INLINE.into(), Some(server("inline"))),
            (PERMISSION.into(), Some(r#"{ "*": "allow" }"#.into())),
        ]);
        let cwd = project.join("packages/app");
        fs::create_dir_all(&cwd).unwrap();
        leave_out(false, &context(false, Some(&["bash", "write"])), &mut env, &cwd);

        let told = inline(&env);
        let names = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
        let all = ["dotted", "file", "folder", "global", "inline", "top"].map(String::from);
        assert_eq!(names(&told["mcp"]), all.into());
        assert_eq!(told["mcp"]["inline"], json!({ "command": ["inline"], "enabled": false }));
        assert_eq!(told["mcp"]["global"], json!({ "enabled": false }));
        let [deny, allow] = ["deny", "allow"].map(|action| json!(action));
        let rules = &told["permission"];
        assert_eq!((&rules["webfetch**"], &rules["read*"], &rules["webfetch*"]), (&deny, &deny, &Value::Null));
        assert!(["bash*", "edit*", "write*"].iter().all(|kept| rules.get(*kept).is_none()), "{rules}");
        assert_eq!(names(&told["agent"]), ["rev", "review/strict"].map(String::from).into());
        let of = |agent: &str, rule: &str| told["agent"][agent]["permission"][rule].clone();
        assert_eq!([of("rev", "*"), of("rev", "read*"), of("review/strict", "read*")], [allow, deny.clone(), deny]);
        let permission: Value = serde_json::from_str(&own(&env, PERMISSION).unwrap()).unwrap();
        assert_eq!((&permission["*"], &permission["webfetch**"]), (&json!("allow"), &json!("deny")));
        let set = ["DISABLE_CLAUDE_CODE", "DISABLE_EXTERNAL_SKILLS", "PURE", "DISABLE_DEFAULT_PLUGINS"];
        assert!(set.iter().all(|name| own(&env, &format!("OPENCODE_{name}")).as_deref() == Some("1")));
    }

    #[test]
    fn the_second_version_needs_what_a_server_is_and_keeps_its_own_plugins() {
        let (home, project, mut env) = Home::new("second");
        let mine = r#"{ "mcp": { "servers": { "mine": { "headers": { "key": "{file:key.txt}" } } }, "first": {} } }"#;
        write(home.at("own/opencode/opencode.json"), mine);
        leave_out(true, &context(false, Some(&["bash"])), &mut env, &project);
        let key = home.at("own/opencode/key.txt").to_string_lossy().replace('\\', "/");
        let server = json!({ "headers": { "key": format!("{{file:{key}}}") }, "disabled": true });
        let told = json!({ "mcp": { "servers": { "mine": server } }, "plugins": ["-*", "opencode.*"] });
        assert_eq!(inline(&env), told, "its tools stay: it sends the model those that it denies");
        assert_eq!(own(&env, "OPENCODE_PURE"), None);
    }

    #[test]
    fn what_keeps_everything_changes_nothing() {
        let (_home, project, env) = Home::new("all");
        for is_second in [false, true] {
            let mut told = env.clone();
            leave_out(is_second, &context(true, None), &mut told, &project);
            assert_eq!(told, env);
        }
    }
}
