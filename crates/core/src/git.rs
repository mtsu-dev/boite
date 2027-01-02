//! Git, the program. How it is run and what it prints is known here and nowhere else.
//!
//! It runs away from the person's hooks, monitors and password prompts, speaks English, and names files as bytes: a
//! name that is not UTF-8 is shown as well as it can be and breaks no list.

mod diff;
mod status;

pub use status::{Vast, look};

use crate::{
    error::{Error, Result, log, refuse},
    files,
    logs::story,
    router::Routes,
};
use api::{
    ThreadId,
    git::{Diff, Status},
    logs::Level,
    threads::ThreadParams,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    io::{self, ErrorKind},
    path::PathBuf,
    process::Output,
    time::{Duration, Instant},
};
use tokio::{
    process::Command,
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};

/// Longer than any look at a repository on this machine should take.
const LIMIT: Duration = Duration::from_secs(30);
/// One that took this long is told in the log.
const SLOW: Duration = Duration::from_secs(5);
/// How many short ones run at once. The next waits, and that is not counted against it.
static ROOM: Semaphore = Semaphore::const_new(8);
/// Each one at work holds one of these, and the end of the core all of them.
static WORK: Semaphore = Semaphore::const_new(ALL as usize);
const ALL: u32 = 1 << 16;
/// How long the core waits as it ends for those at work.
const LAST: Duration = Duration::from_secs(2);
/// Those whose complaint is an answer: there is no such name.
const QUESTIONS: [&str; 5] = ["rev-parse", "symbolic-ref", "show-ref", "merge-base", "check-ignore"];
/// Those that answer "no" with a 1 and no word: a setting nobody made, two things that differ, an object not there, a
/// file that was there already.
const SILENT_NO: [&str; 4] = ["config", "diff", "cat-file", "checkout-index"];

/// The name of a tree without files, in either format of git.
const NOTHING: [&str; 2] =
    ["4b825dc642cb6eb9a060e54bf8d69288fbee4904", "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"];

/// Has none begin any more, and lets those at work come to their end: one that is cut leaves its lock in the repository,
/// and nobody gets past that. One that takes longer is cut all the same.
pub async fn close() {
    let all = host::task::spawn(async { WORK.acquire_many(ALL).await.map(SemaphorePermit::forget) });
    let _ = timeout(LAST, all).await;
}

/// Git in one folder.
#[derive(Clone)]
pub struct Git {
    cwd: PathBuf,
    /// Where the repository is, when git would not find it from the folder.
    store: Option<PathBuf>,
    /// An index of ours, for what must not touch the person's.
    index: Option<PathBuf>,
    /// Where it finds objects besides those of the repository.
    objects: Option<PathBuf>,
    settings: Vec<String>,
    /// Runs with the hooks and the monitor of the person, for what that person would have done by hand.
    as_person: bool,
    /// Leaves the processor to all others.
    is_behind: bool,
    /// The conversation that asks: what git complains of is said of it.
    thread: Option<ThreadId>,
    limit: Duration,
}

impl Git {
    pub fn at(cwd: impl Into<PathBuf>) -> Self {
        Self {
            cwd: cwd.into(),
            store: None,
            index: None,
            objects: None,
            settings: vec![],
            as_person: false,
            is_behind: false,
            thread: None,
            limit: LIMIT,
        }
    }

    pub fn with_store(self, store: PathBuf) -> Self {
        Self { store: Some(store), ..self }
    }

    pub fn with_index(self, index: PathBuf) -> Self {
        Self { index: Some(index), ..self }
    }

    /// The same, on the files of another folder.
    pub fn over(self, cwd: PathBuf) -> Self {
        Self { cwd, ..self }
    }

    pub fn with_objects(self, objects: PathBuf) -> Self {
        Self { objects: Some(objects), ..self }
    }

    /// Has it convert no file, whatever the filters of the repository are: an agent can write them, and they are
    /// commands. Says whether there are any.
    pub async fn unfiltered(mut self) -> Result<(Self, bool)> {
        // One without any setting has nothing to list.
        let names = self.finish(["config", "--null", "--name-only", "--list"], &[]).await?.stdout;
        let names = records(&names).map(String::from_utf8_lossy).collect::<Vec<_>>();
        let filters: BTreeSet<_> = names.iter().filter_map(|name| filter_of(name)).collect();
        for filter in &filters {
            let none = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
            self.settings.extend(none.map(|(name, value)| format!("{filter}.{name}={value}")));
        }
        // It would refuse a file whose line endings it does not give back by itself.
        self.settings.push("core.safecrlf=false".into());
        let any = !filters.is_empty();
        Ok((self, any))
    }

    /// Has it leave every byte of a file alone, whatever it is told to do to line endings and the like. `id` is the name
    /// of anything in the repository.
    pub fn verbatim(mut self, id: &str) -> Self {
        let attributes = format!("attr.tree={}", nothing(id));
        let settings = [&*attributes, "core.attributesFile=/dev/null", "core.autocrlf=false", "core.eol=lf"];
        self.settings.extend(settings.map(Into::into));
        self
    }

    pub fn of(self, thread: ThreadId) -> Self {
        Self { thread: Some(thread), ..self }
    }

    pub fn of_person(self) -> Self {
        Self { as_person: true, ..self }
    }

    pub fn behind(self) -> Self {
        Self { is_behind: true, ..self }
    }

    pub fn within(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// Runs it, whatever it says.
    pub async fn finish<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>, input: &[u8]) -> Result<Output> {
        let mut command = if self.is_behind { behind(host::git()) } else { Command::new(host::git()) };
        command.current_dir(&self.cwd).args(["--no-optional-locks", "--literal-pathspecs"]);
        // Git reads this name on every system. Long paths are a matter of Windows only.
        let apart = ["core.hooksPath=/dev/null", "core.fsmonitor="].into_iter().filter(|_| !self.as_person);
        for setting in apart.chain(["core.longpaths=true", "log.showSignature=false"]) {
            command.args(["-c", setting]);
        }
        for setting in &self.settings {
            command.args(["-c", setting]);
        }
        let args: Vec<_> = args.into_iter().map(|arg| arg.as_ref().to_os_string()).collect();
        command.args(&args);
        let english = [("LC_ALL", "C"), ("LANGUAGE", "en")];
        for (name, value) in english.into_iter().chain([("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")]) {
            command.env(name, value);
        }
        // One that is asked to end takes apart what it has made, for as long as that takes, and whoever comes by
        // meanwhile finds a folder without a repository. We have a way of our own: `worktrees::undo`.
        command.kill_on_drop(subcommand(&args) == "worktree add");
        // A core started by a hook or a script of the person would work in that repository instead.
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_ASKPASS", "SSH_ASKPASS"] {
            command.env_remove(name);
        }
        if let Some(store) = &self.store {
            command.env("GIT_DIR", store).env("GIT_WORK_TREE", &self.cwd);
        }
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        if let Some(objects) = &self.objects {
            command.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects);
        }
        let _room = if self.limit <= LIMIT { Some(ROOM.acquire().await?) } else { None };
        let _work = WORK.acquire().await?;
        let began = Instant::now();
        let ended = host::run(command, input, self.limit).await;
        let took = began.elapsed();
        self.tell(&subcommand(&args), ended.as_ref().ok(), took);
        match ended {
            Ok(output) => Ok(output),
            Err(_) if took >= self.limit => {
                refuse!("git {} did not answer within {} s", subcommand(&args), self.limit.as_secs())
            }
            Err(error) if self.cwd.is_dir() => match error.downcast_ref::<io::Error>().map(io::Error::kind) {
                Some(ErrorKind::NotFound) => {
                    if host::OS == "macos" {
                        refuse!(
                            { "says": "git-none-mac" },
                            "this Mac has no git: run xcode-select --install in a terminal, or install git another way"
                        )
                    }
                    let why = format!("{error:#}");
                    refuse!(
                        { "says": "git-none", "why": why },
                        "git did not start ({why}): install it, or put it on PATH"
                    )
                }
                _ => Err(error.into()),
            },
            // A program that starts in a folder that is gone fails as one that is not installed.
            Err(_) => {
                let folder = self.cwd.display();
                let data = json!({ "field": "cwd", "path": self.cwd, "expected": "an existing folder" });
                let why = "does not exist any more: it was deleted, moved or renamed";
                Err(Error::Because(format!("the folder {folder} {why}"), data))
            }
        }
    }

    /// Says in the log what went wrong or took long, never what it was given.
    fn tell(&self, what: &str, output: Option<&Output>, took: Duration) {
        let of = self.thread.map_or_else(String::new, |thread| format!("{thread}: "));
        let is_late = took >= self.limit;
        let took = took.as_secs_f32();
        match output {
            None if is_late => {
                self.warn("git.timeout", format!("git {what} did not end within {} s", self.limit.as_secs()));
            }
            // Who asked for it hears why.
            None => log!(Debug, "{of}git {what} did not start"),
            Some(output) if !output.status.success() => {
                let said = String::from_utf8_lossy(&output.stderr);
                let code = output.status.code().unwrap_or(-1);
                let why = first(&said).unwrap_or_default();
                if is_answer(what, code, &said) {
                    log!(Debug, "{of}git {what} ended with {code} after {took:.1} s: {why}");
                } else {
                    self.warn("git.failed", format!("git {what} ended with {code} after {took:.1} s: {why}"));
                }
            }
            Some(_) if took > SLOW.as_secs_f32() => log!(Debug, "{of}git {what} took {took:.1} s"),
            Some(_) => {}
        }
    }

    fn warn(&self, event: &str, message: String) {
        match self.thread {
            Some(thread) => story::about(thread, Level::Warn, ("git", event), message, Value::Null),
            None => story::told(Level::Warn, "git", event, message, Value::Null),
        }
    }

    /// What it prints, or its complaint for the person.
    pub async fn feed<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>, input: &[u8]) -> Result<Vec<u8>> {
        let args: Vec<_> = args.into_iter().map(|arg| arg.as_ref().to_os_string()).collect();
        let output = self.finish(&args, input).await?;
        if !output.status.success() {
            return Err(self.complaint(&subcommand(&args), &output));
        }
        Ok(output.stdout)
    }

    pub async fn run<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<Vec<u8>> {
        self.feed(args, &[]).await
    }

    /// The one line it prints.
    pub async fn line<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<String> {
        Ok(line(&self.run(args).await?))
    }

    /// The same for a question whose answer can be no.
    pub async fn ask<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<Option<String>> {
        let output = self.finish(args, &[]).await?;
        Ok(output.status.success().then(|| line(&output.stdout)))
    }

    /// Whether something in it is committed nowhere. A person may have told git to say nothing of new files.
    pub async fn is_dirty(&self) -> Result<bool> {
        Ok(!self.run(["status", "--porcelain", "-z", "--untracked-files=normal"]).await?.is_empty())
    }

    /// The same, or something that git was told to leave out of what it says: it removes that without a word.
    pub async fn has_own_files(&self) -> Result<bool> {
        let all = ["status", "--porcelain", "-z", "--untracked-files=normal", "--ignored=matching"];
        Ok(!self.run(all).await?.is_empty())
    }

    fn complaint(&self, what: &str, output: &Output) -> Error {
        let said = String::from_utf8_lossy(&output.stderr);
        let line = first(&said);
        if is_outside(&said) {
            let line = line.unwrap_or_default();
            return match self.thread {
                Some(thread) => Error::Because(
                    format!("the working directory of thread {thread} is not inside a git repository: {line}"),
                    json!({ "reason": OUTSIDE, "threadId": thread }),
                ),
                None => Error::Because(
                    format!("{} is not inside a git repository: {line}", self.cwd.display()),
                    json!({ "reason": OUTSIDE }),
                ),
            };
        }
        let code = output.status.code().unwrap_or(-1);
        let why = line.map_or_else(|| format!("exit {code}"), Into::into);
        let of = self.thread.map_or_else(String::new, |thread| format!(" on thread {thread}"));
        let mut data = if is_full(&said) {
            json!({ "says": "disk-full", "subcommand": what, "code": code })
        } else if is_broken(&said) {
            json!({ "says": "git-broken", "subcommand": what, "code": code })
        } else {
            json!({ "says": "git-failed", "subcommand": what, "code": code, "why": why })
        };
        if let Some(thread) = self.thread {
            data["threadId"] = json!(thread);
        }
        Error::Because(format!("git {what} failed{of}: {why}"), data)
    }
}

/// A program that leaves the processor to all others. Only for the systems that have `nice`.
fn behind(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new("nice");
    command.args(["-n", "19"]).arg(program);
    command
}

/// The empty tree of a repository that names what it has like this.
pub fn nothing(id: &str) -> &'static str {
    NOTHING[usize::from(id.len() == 64)]
}

/// `worktree add` for a command of two words, and never what it was given.
fn subcommand(args: &[impl AsRef<OsStr>]) -> String {
    let mut words = args.iter().map(|arg| arg.as_ref().to_string_lossy()).peekable();
    while let Some(option) = words.next_if(|word| word.starts_with('-')) {
        // The value of a setting.
        words.next_if(|_| option == "-c");
    }
    let first = words.next().unwrap_or_default().into_owned();
    match words.next().filter(|word| !word.starts_with('-')) {
        Some(second) if ["worktree", "stash", "remote"].contains(&&*first) => format!("{first} {second}"),
        _ => first,
    }
}

fn first(said: &str) -> Option<&str> {
    said.lines().map(str::trim).find(|line| !line.is_empty())
}

/// Whether what ended with that code has answered, and did not fail.
fn is_answer(what: &str, code: i32, said: &str) -> bool {
    let is_no = code == 1 && first(said).is_none() && SILENT_NO.contains(&what);
    QUESTIONS.contains(&what) || is_no || is_outside(said)
}

fn is_outside(said: &str) -> bool {
    said.to_lowercase().contains("not a git repository")
}

/// Whether the disk took no more of what it wrote.
fn is_full(said: &str) -> bool {
    let said = said.to_lowercase();
    ["no space left on device", "quota exceeded"].iter().any(|why| said.contains(why))
}

/// Whether it misses what the repository itself should hold.
fn is_broken(said: &str) -> bool {
    let said = said.to_lowercase();
    // It names the same files when it may not read or write them.
    if is_full(&said) || said.contains("permission denied") {
        return false;
    }
    let lost = ["bad object head", "bad tree object", "unable to read tree", "unable to read sha1 file"];
    let odd = ["object file", "loose object", "packfile", "index file corrupt", "index file smaller"];
    lost.iter().chain(&odd).any(|why| said.contains(why))
}

/// The filter a setting is about: `filter.lfs` for `filter.lfs.clean`.
fn filter_of(name: &str) -> Option<&str> {
    let (filter, what) = name.rsplit_once('.')?;
    let is_filter = filter.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("filter."));
    (is_filter && ["clean", "smudge", "process", "required"].contains(&what)).then_some(filter)
}

/// How a client knows that git has nothing to say of a folder.
pub const OUTSIDE: &str = "not-a-repository";

fn line(output: &[u8]) -> String {
    String::from_utf8_lossy(output).trim_end_matches(['\n', '\r']).into()
}

/// The records of an output made with `-z`.
pub fn records(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == 0).filter(|record| !record.is_empty())
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Status, _>(|ctx, ThreadParams { thread_id }| async move {
        let (cwd, _) = files::folder_for(ctx, thread_id).await?;
        status::of(ctx.app, thread_id, &cwd).await
    });
    routes.call::<Diff, _>(diff::diff);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_git_that_does_not_answer_is_named() {
        let git = Git::at(std::env::temp_dir()).within(Duration::from_secs(1));
        let refused = git.run(["-c", "alias.wait=!sleep 60", "wait"]).await.unwrap_err();
        assert_eq!(refused.problem().message, "git wait did not answer within 1 s");
    }

    #[test]
    fn a_repository_that_lost_something_is_told_from_a_refusal() {
        for said in
            ["fatal: bad object HEAD", "error: object file .git/objects/ab/c is empty", "fatal: index file corrupt"]
        {
            assert!(is_broken(said), "{said}");
        }
        for said in [
            "fatal: bad object 1234567",
            "error: failed to push some refs",
            "fatal: not a git repository",
            "error: unable to write loose object file: No space left on device",
            "error: unable to open loose object ab12: Permission denied",
        ] {
            assert!(!is_broken(said), "{said}");
        }
        assert!(is_full("error: unable to write loose object file: No space left on device"));
    }

    #[test]
    fn a_setting_nobody_made_is_no_failure_of_git() {
        for what in ["config", "diff", "cat-file"] {
            assert!(is_answer(what, 1, ""), "git {what}");
            assert!(!is_answer(what, 128, "fatal: bad config line 3"), "git {what}");
        }
        assert!(is_answer("status", 128, "fatal: not a git repository"));
        assert!(!is_answer("commit", 1, ""), "it says why on its other output");
    }
}
