//! What git itself did during a turn. A pull brings the work of others, and a stash that is popped the person's own:
//! neither is the agent's, so neither goes when the turn is taken back. What it committed is.
//!
//! Git writes down every move of `HEAD` in a log, with what it was doing. Where that says nothing that makes sense, all
//! of it counts as git's.

use crate::{
    error::{Error, Result, refuse},
    git::{Git, records},
    snapshot::{Change, Repository, changes},
};
use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::SeekFrom,
    path::Path,
};
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt, AsyncSeekExt},
    join,
};

/// More moves than this in one turn, or a longer log, are not read, and the turn keeps its files.
const MOST_MOVES: usize = 64;
const MOST_LOG: u64 = 4 << 20;
const MOST_ENTRIES: u64 = 4096;

/// Where git stands at some moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// Empty on a branch without any commit.
    commit: String,
    /// How long the log of its moves is, in bytes. Refs that are in a table have no such file, and entries are counted.
    log: u64,
    in_table: bool,
    /// What is put aside, the newest first: the commit, and when and why. None where git could not list it.
    stash: Option<Vec<String>>,
}

/// The files of a turn that git or somebody else changed too, by their names in the folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Brought {
    /// They are as git left them.
    #[serde(alias = "incoming")]
    pub alone: HashSet<String>,
    /// Somebody else changed them as well: nobody can take back the one without the other.
    pub mixed: HashSet<String>,
}

impl Brought {
    /// With what somebody wrote once the turn was over.
    pub fn and(mut self, since: HashSet<String>) -> Self {
        self.alone.retain(|name| !since.contains(name));
        self.mixed.extend(since);
        self
    }
}

/// One thing git did, from a commit to another.
#[derive(Debug, PartialEq)]
struct Move {
    from: String,
    to: String,
    /// Somebody committed what was there: these are the changes of the turn itself.
    is_commit: bool,
}

impl Head {
    /// None in a folder that is in no repository.
    pub async fn read(folder: &Path) -> Result<Option<Self>> {
        let git = Git::at(folder);
        let known = ["rev-parse", "--git-path", "logs/HEAD", "--show-ref-format", "HEAD"];
        // Without the check of signatures, which runs a program of the repository.
        let entries = ["stash", "list", "--no-show-signature", "--date=raw", "--format=%H%x09%gd%x09%gs"];
        let (known, stash) = join!(git.finish(known, &[]), git.finish(entries, &[]));
        let known = known?;
        let said = String::from_utf8_lossy(&known.stdout).into_owned();
        let mut lines = said.lines();
        // Before the first commit, it says these two and fails.
        let (Some(log), Some(format)) = (lines.next(), lines.next()) else {
            // One that is broken says something else.
            if String::from_utf8_lossy(&known.stderr).contains("not a git repository (or any") {
                return Ok(None);
            }
            refuse!({ "says": "git-where" }, "Git could not say where this folder stands.");
        };
        let commit = lines.next().filter(|_| known.status.success()).unwrap_or_default().to_owned();
        if commit.is_empty() && git.ask(["symbolic-ref", "--quiet", "HEAD"]).await?.is_none() {
            refuse!({ "says": "git-head" }, "HEAD names no commit and no branch.");
        }
        let stash = stash.ok().filter(|stash| stash.status.success());
        let stash = stash.map(|stash| String::from_utf8_lossy(&stash.stdout).lines().map(Into::into).collect());
        let in_table = format == "reftable";
        let log = if !in_table {
            fs::metadata(folder.join(log)).await.map_or(0, |log| log.len())
        } else if commit.is_empty() {
            0
        } else {
            let count = git.ask(["rev-list", "--walk-reflogs", "--count", "HEAD", "--"]).await?;
            count.and_then(|count| count.parse().ok()).unwrap_or(0)
        };
        Ok(Some(Self { commit, log, in_table, stash }))
    }

    /// How a repository begins that is made during a turn.
    pub fn before_any(&self) -> Self {
        Self { in_table: self.in_table, stash: Some(vec![]), ..Self::default() }
    }

    fn moved(&self, after: &Self) -> bool {
        (&self.commit, self.log, self.in_table) != (&after.commit, after.log, after.in_table)
    }
}

/// Which of the files that changed in a turn git changed between two moments.
pub async fn brought(
    repository: &Repository,
    (before, after): (&Head, &Head),
    tree: &str,
    changed: &HashMap<String, Option<Change>>,
) -> Result<Brought> {
    let (Some(aside), Some(left)) = (&before.stash, &after.stash) else {
        refuse!(
            { "says": "git-stash" },
            "Git could not list what is in the stash, so nobody knows what came back out of it."
        );
    };
    let git = repository.theirs();
    let mut brought = if before.moved(after) {
        moved(repository, &git, (before, after), tree, changed).await?
    } else {
        Brought::default()
    };
    for commit in dropped(aside, left) {
        let kept = format!("{commit}^1");
        let compare = ["diff-tree", "-r", "-z", "--name-only", "--no-renames", "--relative", &kept, commit];
        // It has the files git did not know only when it was told to take them.
        let new = git.finish(["ls-tree", "-r", "-z", "--name-only", &format!("{commit}^3")], &[]).await?;
        let new = if new.status.success() { new.stdout } else { vec![] };
        let tracked = git.run(compare).await?;
        brought.mixed.extend(names(&tracked).chain(names(&new)).filter(|name| changed.contains_key(name)));
    }
    brought.alone.retain(|name| !brought.mixed.contains(name));
    Ok(brought)
}

/// What is no longer in the stash. What comes goes on top, so what stays is at the bottom, in the same order.
fn dropped<'a>(before: &'a [String], after: &[String]) -> Vec<&'a str> {
    let mut left = after.iter().rev().peekable();
    let gone = before.iter().rev().filter(|entry| left.next_if_eq(entry).is_none());
    gone.filter_map(|entry| entry.split('\t').next()).collect()
}

async fn moved(
    repository: &Repository,
    git: &Git,
    (before, after): (&Head, &Head),
    tree: &str,
    changed: &HashMap<String, Option<Change>>,
) -> Result<Brought> {
    if after.commit.is_empty() {
        refuse!({ "says": "git-head-gone" }, "HEAD is on no commit any more.");
    }
    let moves = match moves(git, &repository.root, before, after).await? {
        Some(moves) => moves,
        None if before.commit == after.commit => {
            refuse!({ "says": "git-came-back" }, "Git moved and came back, and does not say where it was.")
        }
        None => vec![Move { from: before.commit.clone(), to: after.commit.clone(), is_commit: false }],
    };
    let prefix = git.line(["rev-parse", "--show-prefix"]).await?;
    let touched = moves.iter().filter(|step| step.from != step.to).map(|step| async move {
        let all = ["ls-tree", "-r", "-z", "--name-only", "--full-tree", &step.to];
        let some = ["diff-tree", "-r", "-z", "--name-only", "--no-renames", &step.from, &step.to];
        let touched = if step.from.is_empty() { git.run(all).await? } else { git.run(some).await? };
        Ok::<_, Error>((step.is_commit, touched))
    });
    let (mut by_git, mut by_commit, mut ignores) = (HashSet::new(), HashSet::new(), false);
    for (is_commit, touched) in try_join_all(touched).await? {
        for name in names(&touched) {
            // One above the folder counts too.
            let rules = name.strip_suffix(".gitignore").filter(|folder| folder.is_empty() || folder.ends_with('/'));
            ignores |=
                !is_commit && rules.is_some_and(|folder| prefix.starts_with(folder) || folder.starts_with(&prefix));
            if let Some(name) = name.strip_prefix(&prefix) {
                if is_commit { &mut by_commit } else { &mut by_git }.insert(name.to_owned());
            }
        }
    }
    // How the files of the turn's end differ from the last commit.
    let apart = changes(git, &after.commit, tree).await?;
    let apart: HashMap<_, _> = apart.iter().map(|change| (String::from_utf8_lossy(&change.path), change)).collect();
    let mut brought = Brought::default();
    for (name, change) in changed {
        if by_git.contains(name) {
            let is_gits = change.is_some() && !by_commit.contains(name) && !apart.contains_key(&**name);
            if is_gits { &mut brought.alone } else { &mut brought.mixed }.insert(name.clone());
        } else if ignores && let Some(change) = change {
            // Other rules show a file that was there all along, or hide one that still is.
            let is_new = apart.get(&**name).is_some_and(|apart| !apart.from.is_there());
            let shown = !change.from.is_there() && is_new;
            let hidden = !change.to.is_there() && fs::symlink_metadata(repository.root.join(name)).await.is_ok();
            if shown || hidden {
                brought.mixed.insert(name.clone());
            }
        }
    }
    Ok(brought)
}

fn names(output: &[u8]) -> impl Iterator<Item = String> {
    records(output).map(|name| String::from_utf8_lossy(name).into_owned())
}

/// All that git did between two moments, or nothing where its log does not lead from the one to the other.
async fn moves(git: &Git, folder: &Path, before: &Head, after: &Head) -> Result<Option<Vec<Move>>> {
    if before.in_table != after.in_table || after.log <= before.log {
        return Ok(None);
    }
    let mut entries =
        if after.in_table { counted(git, before, after).await? } else { written(git, folder, before, after).await? };
    // A branch that gets another name leaves `HEAD` where it was, and the log says it went to no commit and came back.
    let all = entries.len();
    entries.retain(|(from, to, what)| !(what.starts_with("Branch: renamed ") && (is_none(from) || is_none(to))));
    if entries.is_empty() && all > 0 && before.commit == after.commit {
        return Ok(Some(vec![]));
    }
    let moves = joined(&before.commit, &after.commit, &entries);
    if moves.len() > MOST_MOVES {
        refuse!(
            { "says": "git-moves", "count": moves.len(), "max": MOST_MOVES },
            "Git moved {} times, and {MOST_MOVES} at most are read.",
            moves.len()
        );
    }
    Ok((!moves.is_empty()).then_some(moves))
}

/// An entry of the log: from where, to where, and what git says it did.
type Entry = (String, String, String);

async fn written(git: &Git, folder: &Path, before: &Head, after: &Head) -> Result<Vec<Entry>> {
    let length = after.log - before.log;
    if length > MOST_LOG {
        refuse!(
            { "says": "git-log-bytes", "length": length, "max": MOST_LOG },
            "The log of git grew by {length} bytes, and {MOST_LOG} at most are read."
        );
    }
    let path = folder.join(git.line(["rev-parse", "--git-path", "logs/HEAD"]).await?);
    let mut file = File::open(path).await?;
    file.seek(SeekFrom::Start(before.log)).await?;
    let mut text = vec![];
    file.take(length).read_to_end(&mut text).await?;
    // `from to who when TAB what`
    let text = String::from_utf8_lossy(&text);
    let entries = text.lines().filter_map(|line| {
        let (sides, what) = line.split_once('\t').unwrap_or((line, ""));
        let mut sides = sides.split(' ');
        Some((sides.next()?.into(), sides.next()?.into(), what.into()))
    });
    Ok(entries.collect())
}

/// A table is read by git alone, the newest entry first, and with one side: each begins where the one before ended.
async fn counted(git: &Git, before: &Head, after: &Head) -> Result<Vec<Entry>> {
    let count = after.log - before.log;
    if count > MOST_ENTRIES {
        refuse!(
            { "says": "git-log-entries", "count": count, "max": MOST_ENTRIES },
            "The log of git grew by {count} entries, and {MOST_ENTRIES} at most are read."
        );
    }
    let most = format!("--max-count={}", count + 1);
    let log = ["log", "--walk-reflogs", "--no-color", "--no-show-signature", &most, "--format=%H%x09%gs", "HEAD", "--"];
    let log = git.line(log).await?;
    let mut entries = log.lines().rev().map(|line| line.split_once('\t').unwrap_or((line, "")));
    let mut at = before.commit.as_str();
    if !at.is_empty() && entries.next().is_none_or(|(commit, _)| commit != at) {
        return Ok(vec![]);
    }
    let entries = entries.map(|(commit, what)| (std::mem::replace(&mut at, commit).into(), commit.into(), what.into()));
    Ok(entries.collect())
}

/// The name git writes where there is no commit.
fn is_none(commit: &str) -> bool {
    commit.bytes().all(|digit| digit == b'0')
}

/// What git says it did, without the subject of the commit that may follow, which can read like anything.
fn act(what: &str) -> &str {
    what.split_once(": ").map_or("", |(act, _)| act)
}

fn is_commit(what: &str) -> bool {
    ["commit", "commit (amend)", "commit (initial)", "revert"].contains(&act(what))
}

/// The run that an entry begins: a rebase makes many, which are one thing.
fn begins(what: &str) -> Option<&str> {
    act(what).strip_suffix(" (start)").filter(|_| !is_commit(what))
}

fn is_rebase(what: &str) -> bool {
    what.starts_with("rebase (") || what.starts_with("rebase -i (")
}

/// Whether an entry is of a run that began before it.
fn is_step(what: &str, run: &str) -> bool {
    let is_of_run = what.strip_prefix(run).is_some_and(|rest| rest.starts_with(" ("));
    !is_commit(what) && begins(what).is_none() && (is_of_run || is_rebase(what))
}

/// The moves that lead from a commit to another, with those of one rebase as one.
fn joined(from: &str, to: &str, entries: &[Entry]) -> Vec<Move> {
    let mut moves: Vec<Move> = vec![];
    let (mut at, mut end, mut run) = (from, 0, None::<&str>);
    for (place, (before, after, what)) in entries.iter().enumerate() {
        // The first commit of a branch has nothing before it. It follows where the turn was.
        let is_first = is_none(before);
        let start = if is_first && (at.is_empty() || act(what) == "commit (initial)") { at } else { before };
        if start != at {
            break;
        }
        // One that began in an earlier turn has no start here.
        let begun = begins(what).or((run.is_none() && !is_commit(what) && is_rebase(what)).then_some("rebase"));
        // A commit that settles a conflict is of the run, when a step of it follows.
        let goes_on = |run: &str| {
            is_step(what, run)
                || entries[place + 1..]
                    .iter()
                    .take_while(|(.., next)| begins(next).is_none())
                    .any(|(.., next)| is_step(next, run))
        };
        match moves.last_mut() {
            Some(last) if begun.is_none() && run.is_some_and(goes_on) => last.to = after.clone(),
            _ => {
                run = begun;
                moves.push(Move { from: start.into(), to: after.clone(), is_commit: is_commit(what) });
            }
        }
        if !is_commit(what) && [" (finish)", " (abort)"].iter().any(|end| act(what).ends_with(end)) {
            run = None;
        }
        at = after;
        if at == to {
            end = moves.len();
        }
    }
    moves.truncate(end);
    moves
}
