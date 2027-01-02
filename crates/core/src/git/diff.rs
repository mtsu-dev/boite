//! One file as it is and as it was at a commit.

use super::{Git, records, status};
use crate::{
    error::{Result, refuse},
    files::{self, Side},
    router::Ctx,
};
use api::git::{DiffParams, GitChangeStatus, GitDiff};
use host::task::spawn_blocking;
use serde_json::Value;
use std::path::{Path, PathBuf};

const PATH: &str = "git.diff path";

/// The revision that somebody asks for: the last commit unless they say. A name for git, and nothing else.
fn revision(ctx: Ctx, asked: Option<Value>) -> Result<String> {
    let revision = match asked {
        None => return Ok("HEAD".into()),
        Some(Value::String(revision)) if revision.is_empty() => return Ok("HEAD".into()),
        Some(Value::String(revision)) if revision == "HEAD" => return Ok(revision),
        _ if ctx.caller.is_guest() => refuse!("git.diff: paired devices compare the working tree with HEAD only"),
        Some(Value::String(revision)) => revision,
        Some(other) => refuse!({ "ref": other.to_string() }, "git.diff ref must be a revision"),
    };
    let is_odd = |letter: char| letter.is_whitespace() || matches!(letter, '\0' | ':');
    if revision.starts_with('-') || revision.contains(is_odd) {
        refuse!({ "ref": revision }, "git.diff refuses the ref {revision}");
    }
    Ok(revision)
}

pub(super) async fn diff(ctx: Ctx, asked: DiffParams) -> Result<GitDiff> {
    let thread = asked.thread_id;
    let revision = revision(ctx, asked.r#ref)?;
    let (cwd, reader) = files::folder_for(ctx, thread).await?;
    let Ok(found) = files::inside(&cwd, (PATH, &asked.path)) else {
        let path = &asked.path;
        refuse!(
            { "says": "diff-outside", "what": PATH, "path": path },
            "{PATH} leaves the thread's working directory: {path}"
        );
    };
    reader.may(&found.absolute)?;
    let (known, old_path) = match asked.old_path {
        Some(Value::Null) => (None, None),
        Some(Value::String(old)) => {
            // What was there may be gone, and a link may lead elsewhere by now: git reads the name.
            let old = files::written(&cwd, ("git.diff oldPath", &old))?;
            (Some(GitChangeStatus::Renamed), Some(old))
        }
        Some(other) => {
            let what = kind(&other);
            refuse!({ "field": "oldPath" }, "git.diff oldPath must be a path, got {what}");
        }
        None => {
            let status = status::of(ctx.app, thread, &cwd).await?;
            let change = status.changes.into_iter().find(|change| change.path == found.relative);
            change.map_or((None, None), |change| (Some(change.status), change.old_path))
        }
    };
    let before = old_path.as_ref().unwrap_or(&found.relative);
    reader.may_recall(before)?;
    let git = Git::at(&cwd).of(thread);
    let held = held(&git, &revision, before).await?;
    let was_program = if let Held::File { is_program, .. } = held { is_program } else { None };
    let (path, revision) = (&asked.path, &revision);
    let new = match repository(&found.absolute, &held, path).await? {
        Some(commit) => Side::Some(named(&commit)),
        None => on_disk(&found.absolute, path).await?,
    };
    let old = match held {
        Held::Nothing => Side::None,
        Held::File { side, .. } => side,
        Held::Repository(commit) => Side::Some(named(&commit)),
    };
    let status = match (&old, &new) {
        (Side::None, Side::None) => {
            refuse!(
                { "says": "diff-gone", "path": path, "ref": revision },
                "git.diff has no file to read at {path}, in the working tree or at {revision}"
            );
        }
        (Side::Large, _) | (_, Side::Large) => {
            let most = files::COMPARED;
            refuse!(
                { "says": "diff-large", "most": most >> 20, "path": path, "ref": revision, "ceilingBytes": most },
                "git.diff will not read {path}: it is over {} MB on one side",
                most >> 20
            );
        }
        (Side::None, _) => GitChangeStatus::Added,
        (_, Side::None) => GitChangeStatus::Deleted,
        _ => GitChangeStatus::Modified,
    };
    let diff = files::compare(found.relative, old_path, known.unwrap_or(status), old, new);
    let is_program = program(&found.absolute);
    let executable = is_program.filter(|is| was_program.is_some_and(|was| was != *is));
    // A person may have told git that the disk does not know which files may be run.
    if executable.is_some() && git.ask(["config", "--type=bool", "core.fileMode"]).await?.as_deref() == Some("false") {
        return Ok(diff);
    }
    Ok(GitDiff { executable, ..diff })
}

/// What a commit has under a name.
enum Held {
    Nothing,
    File {
        side: Side,
        /// Nothing of a link.
        is_program: Option<bool>,
    },
    /// The commit that another repository stood at.
    Repository(String),
}

/// What git itself prints of another repository.
fn named(commit: &str) -> Vec<u8> {
    format!("Subproject commit {commit}\n").into()
}

/// The commit where another repository in this folder stands by now. Refuses any folder of which there is no more to
/// say here: git compares files.
async fn repository(folder: &Path, held: &Held, path: &str) -> Result<Option<String>> {
    let is_folder = folder.symlink_metadata().is_ok_and(|found| found.is_dir());
    if !is_folder || matches!(held, Held::File { .. }) {
        return Ok(None);
    }
    let is_repository = folder.join(".git").symlink_metadata().is_ok();
    if let Held::Repository(before) = held {
        let now = if is_repository { Git::at(folder).ask(["rev-parse", "--verify", "HEAD"]).await? } else { None };
        if now.as_ref().is_some_and(|now| now != before) {
            return Ok(now);
        }
    } else if !is_repository {
        refuse!({ "says": "diff-folder", "path": path }, "git.diff compares files, and {path} is a folder");
    }
    refuse!(
        { "says": "diff-repository", "path": path },
        "git.diff does not look into {path}: it is a git repository of its own"
    );
}

/// Whether a file may be run, where the disk knows that.
fn program(path: &Path) -> Option<bool> {
    let metadata = path.symlink_metadata().ok().filter(|found| found.is_file())?;
    #[cfg(unix)]
    return Some(std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o100 != 0);
    #[cfg(not(unix))]
    return Some(metadata).and(None);
}

/// A name of a commit, from how it was shown: one that is not UTF-8 stands for the one file shown like that.
async fn recorded(git: &Git, revision: &str, path: &str) -> Result<PathBuf> {
    if !path.contains(char::REPLACEMENT_CHARACTER) {
        return Ok(path.into());
    }
    let names = git.finish(["ls-tree", "-r", "-z", "--name-only", revision], &[]).await?.stdout;
    let mut same = records(&names).filter(|name| String::from_utf8_lossy(name) == path);
    Ok(if let (Some(name), None) = (same.next(), same.next()) { host::path_of(name) } else { path.into() })
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        _ => "object",
    }
}

async fn on_disk(path: &Path, shown: &str) -> Result<Side> {
    let file = path.to_owned();
    match spawn_blocking(move || files::side(&file)).await? {
        Ok(side) => Ok(side),
        Err(error) => {
            refuse!({ "path": shown }, "git.diff cannot read {shown} in the working tree: {error}")
        }
    }
}

/// A file as it is at a revision. One that is not there is one thing, and what keeps git from answering another.
async fn held(git: &Git, revision: &str, path: &str) -> Result<Held> {
    // The folder of the conversation itself, which has no name there.
    if path.is_empty() {
        return Ok(Held::Nothing);
    }
    let what = "ls-tree";
    let name = recorded(git, revision, path).await?;
    let args = [what, "--long", "-z", revision, "--"].map(AsRef::as_ref);
    let output = git.finish(args.into_iter().chain([name.as_os_str()]), &[]).await?;
    if !output.status.success() {
        let tree = format!("{revision}^{{tree}}");
        let tree = git.finish(["rev-parse", "--verify", "--quiet", &tree], &[]).await?;
        if tree.status.code() != Some(1) {
            return Err(git.complaint(what, &output));
        }
        // Before the first commit, everything is new.
        if revision == "HEAD" {
            return Ok(Held::Nothing);
        }
        refuse!({ "field": "ref", "ref": revision }, "git.diff found no revision {revision} in this repository");
    }
    // `mode kind id size TAB path`
    let entry = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<_> = entry.split('\t').next().unwrap_or_default().split_whitespace().collect();
    let side = match fields[..] {
        [_, "blob", id, size] => match size.parse::<u64>() {
            Ok(size) if size <= files::COMPARED => Side::Some(git.run(["cat-file", "blob", id]).await?),
            Ok(_) => Side::Large,
            // Git says `BAD` of one that is lost.
            Err(_) => {
                let why = format!("it names {id}, which the repository does not hold");
                refuse!({ "ref": revision, "object": id }, "git.diff cannot read {revision}:./{path}: {why}")
            }
        },
        [_, "commit", id, _] => return Ok(Held::Repository(id.into())),
        _ => return Ok(Held::Nothing),
    };
    Ok(Held::File { side, is_program: fields[0].starts_with("100").then(|| fields[0] == "100755") })
}
