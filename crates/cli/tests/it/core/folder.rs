//! The folder of a test, and the project in it.

use super::{PATIENCE, story::Story};
use api::ThreadId;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    thread,
    time::Duration,
};

/// The programs of the agents that a core looks for.
const AGENTS: [&str; 11] =
    ["agy", "claude", "codex", "dsh", "grok", "hermes", "muse", "opencode", "opencode2", "pi", "vibe-acp"];

/// A folder that goes with the test, and what the cores in it say of their work.
pub struct Folder(PathBuf, pub Story);

impl Folder {
    pub fn new() -> Self {
        super::built::check();
        static MADE: AtomicU32 = AtomicU32::new(0);
        // Where it really is, for an agent in it says so.
        let folder = host::real(env::temp_dir()).unwrap().join(format!(
            "boite-it-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Relaxed)
        ));
        fs::create_dir_all(folder.join("project")).unwrap();
        fs::create_dir(folder.join("bin")).unwrap();
        Self::at(folder)
    }

    pub fn at(folder: PathBuf) -> Self {
        let story = Story::beside(&folder);
        Self(folder, story)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Where the core keeps everything.
    pub fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    /// The machine went down with the core that just crashed: nothing the host started is left.
    pub fn goes_down(&self) {
        self.journal().execute("UPDATE runs SET data = json_set(data, '$.child', 1)", []).unwrap();
    }

    /// The home folder of whoever its core works for.
    pub fn home(&self) -> PathBuf {
        self.0.join("home")
    }

    /// The `PATH` of its core: its own `bin`, then what this machine has but for the agents. A core asks those it finds
    /// for their models, and twenty tests at once would start each of them twenty times.
    pub fn programs(&self) -> String {
        let has = |folder: &Path, name: &str| {
            ["", ".exe", ".cmd"].iter().any(|end| folder.join(format!("{name}{end}")).is_file())
        };
        let is_plain = |folder: &PathBuf| !AGENTS.iter().any(|name| has(folder, name));
        let machine = env::var_os("PATH").unwrap_or_default();
        // One with Git stays all the same if no other has it.
        let lacks_git = !env::split_paths(&machine).any(|folder| is_plain(&folder) && has(&folder, "git"));
        let stays = |folder: &PathBuf| is_plain(folder) || lacks_git && has(folder, "git");
        let folders = env::split_paths(&machine).filter(stays);
        env::join_paths([self.0.join("bin")].into_iter().chain(folders)).unwrap().into_string().unwrap()
    }

    /// Has the core find an agent of this machine, and the Node beside it.
    pub fn brings(&self, agent: &Path) {
        let bin = self.0.join("bin");
        for program in [agent.to_path_buf(), agent.with_file_name("node")].iter().filter(|program| program.is_file()) {
            let here = bin.join(program.file_name().unwrap());
            match program.extension() {
                // It names what it starts from its own folder.
                Some(_) => fs::write(here, format!("@\"{}\" %*\r\n", program.display())).unwrap(),
                None => host::link_file(program, &here).unwrap(),
            }
        }
        // On Windows npm has the packages beside the scripts that start them, and Boite starts no script.
        let packages = agent.with_file_name("node_modules");
        if packages.is_dir() {
            host::link_folder(&packages, &bin.join("node_modules")).unwrap();
        }
    }

    /// Adds a test agent of another name. It offers these models, each at two levels and at the speed `fast`.
    pub fn offers(&self, id: &str, models: &[&str]) {
        let shipped = include_str!("../../../../../packages/core/src/providers/shipped/echo.json");
        let mut file: Value = serde_json::from_str(shipped).unwrap();
        let levels = file["models"][0]["effort"].clone();
        let model = |id: &&str| {
            let speeds = [json!({ "id": "fast", "label": "Fast" })];
            json!({ "id": id, "name": id, "effort": levels, "speeds": speeds })
        };
        file["models"] = models.iter().map(model).collect();
        file["profiles"][env::consts::OS]["executable"] =
            json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
        (file["id"], file["name"]) = (json!(id), json!(id));
        write(&self.data(), &format!("providers/{id}.json"), file.to_string());
    }

    /// The journal, for what no client can do to it.
    pub fn journal(&self) -> rusqlite::Connection {
        let journal = rusqlite::Connection::open(self.data().join("boite.db")).unwrap();
        journal.busy_timeout(PATIENCE).unwrap();
        journal
    }

    /// The process that has the only conversation, as the journal knows it.
    pub fn agent(&self) -> Value {
        let run = self.journal().query_row("SELECT data FROM runs", (), |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&run).unwrap()["child"].clone()
    }

    /// The files outside the core's own folder that hold some words.
    pub fn holding(&self, words: &str) -> Vec<PathBuf> {
        fn look(folder: &Path, words: &str) -> Vec<PathBuf> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            let held = entries.flat_map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => look(&entry.path(), words),
                Ok(kind) if kind.is_file() && has(&entry.path(), words) => vec![entry.path()],
                _ => vec![],
            });
            held.collect()
        }
        fn has(file: &Path, words: &str) -> bool {
            fs::read(file).is_ok_and(|bytes| bytes.windows(words.len()).any(|part| part == words.as_bytes()))
        }
        look(self.path(), words).into_iter().filter(|file| !file.starts_with(self.data())).collect()
    }

    /// Has a conversation be on a model that its account listed when it was chosen.
    pub fn is_on(&self, thread: ThreadId, model: &str, effort: &str) {
        let sql = "UPDATE threads SET data = json_set(data, '$.model', ?2, '$.effort', ?3) WHERE id = ?1";
        assert_eq!(self.journal().execute(sql, [&*thread.to_string(), model, effort]).unwrap(), 1);
    }

    /// Has every conversation be one its agent never heard of, by the name of `session`.
    pub fn lose(&self, session: &str) {
        self.journal().execute("UPDATE threads SET data = json_set(data, '$.sessionId', ?1)", [session]).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // What its core had at work may still write there for a moment.
        for _ in 0..40 {
            if fs::remove_dir_all(&self.0).is_ok() || !thaw(&self.0) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let why = format!("{} stays: nobody can erase the copies of worktrees in it", self.0.display());
        if thread::panicking() { eprintln!("{why}") } else { panic!("{why}") }
    }
}

/// Lets everybody write in the subvolumes of a folder: a seed is read-only, and does not go before. Says whether there
/// are any.
fn thaw(folder: &Path) -> bool {
    let mut any = false;
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let path = entry.path();
            if host::subvolume::id(&path).is_ok() {
                any = true;
                let _ = host::subvolume::freeze(&path, false);
            }
            any |= thaw(&path);
        }
    }
    any
}

/// Git as a person who set nothing up has it. It tidies nothing behind the test, which would find files that go again.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let identity = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "init.defaultBranch=main"];
    let mut git = Command::new("git");
    git.current_dir(folder).args(identity).args(["-c", "maintenance.auto=false"]);
    let output = git.args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().into()
}

pub fn write(folder: &Path, name: &str, text: impl AsRef<[u8]>) {
    fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
    fs::write(folder.join(name), text).unwrap();
}

/// Has the core find a release of an agent as it installs one. The files it is made of are there already.
pub fn install(data: &Path, agent: &str, files: &[&str]) {
    let release = data.join(format!("agents/{agent}/releases/1.0.0"));
    let whole = json!({ "version": "1.0.0", "files": files, "installedAt": 1 });
    write(&release, ".install-complete.json", whole.to_string());
    host::link_folder(&release, &data.join(format!("agents/{agent}/current"))).unwrap();
}

/// The project of a test, with a first commit.
pub fn repository(folder: &Folder) -> PathBuf {
    let project = folder.path().join("project");
    write(&project, "src/main.rs", "one\ntwo\n");
    write(&project, "old name.txt", "a file that will have another name\n".repeat(5));
    git(&project, &["init", "-q"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    project
}

/// Has the next checkout of a repository take that many seconds, and those after it as long as they do. Gives a file
/// that is there once that one has begun.
pub fn slow_checkout(project: &Path, seconds: u32) -> PathBuf {
    let begun = project.with_file_name("a checkout has begun");
    let at = begun.to_string_lossy().replace('\\', "/");
    write(project, ".git/info/attributes", "main.rs filter=slow\n");
    let does = format!("test -e '{at}' || {{ : > '{at}'; sleep {seconds}; }}; cat");
    git(project, &["config", "filter.slow.smudge", &does]);
    begun
}

/// Has whoever looks at what changed in a worktree wait there until the file it gives is there.
pub fn slow_look(project: &Path, worktree: &Path) -> PathBuf {
    let seen = project.with_file_name("it may be seen");
    let at = seen.to_string_lossy().replace('\\', "/");
    write(project, ".git/info/attributes", "main.rs filter=slow\n");
    // The folder of the repository itself has no such file.
    let does = format!("test -f .git && until test -e '{at}'; do sleep 0.1; done; cat");
    git(project, &["config", "filter.slow.clean", &does]);
    // Its time is another one, so Git reads it again.
    write(worktree, "src/main.rs", fs::read(worktree.join("src/main.rs")).unwrap());
    seen
}
