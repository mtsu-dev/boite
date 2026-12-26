//! One file as it is and as it was at a commit.

use super::{Git, status};
use crate::{
    error::{Error, Result, refuse},
    files::{self, Side},
    router::Ctx,
};
use api::git::{DiffParams, GitChangeStatus, GitDiff};
use host::task::spawn_blocking;
use serde_json::{Value, json};
use std::path::Path;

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
    let found = files::inside(&cwd, (PATH, &asked.path))?;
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
    let old = blob(&Git::at(&cwd).of(thread), &revision, before).await?;
    let new = on_disk(&found.absolute, &asked.path).await?;
    let (path, revision) = (&asked.path, &revision);
    let status = match (&old, &new) {
        (Side::None, Side::None) => {
            let data = json!({ "path": path, "ref": revision });
            let why = format!("git.diff has no file to read at {path}, in the working tree or at {revision}");
            return Err(Error::Because(why, data));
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
    Ok(files::compare(found.relative, old_path, known.unwrap_or(status), old, new))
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
async fn blob(git: &Git, revision: &str, path: &str) -> Result<Side> {
    let what = "ls-tree";
    let output = git.finish([what, "--long", "-z", revision, "--", path], &[]).await?;
    if !output.status.success() {
        let tree = format!("{revision}^{{tree}}");
        let tree = git.finish(["rev-parse", "--verify", "--quiet", &tree], &[]).await?;
        if tree.status.code() != Some(1) {
            return Err(git.complaint(what, &output));
        }
        // Before the first commit, everything is new.
        if revision == "HEAD" {
            return Ok(Side::None);
        }
        refuse!({ "field": "ref", "ref": revision }, "git.diff found no revision {revision} in this repository");
    }
    // `mode kind id size TAB path`
    let entry = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<_> = entry.split('\t').next().unwrap_or_default().split_whitespace().collect();
    match fields[..] {
        [_, "blob", id, size] => match size.parse::<u64>() {
            Ok(size) if size <= files::COMPARED => Ok(Side::Some(git.run(["cat-file", "blob", id]).await?)),
            Ok(_) => Ok(Side::Large),
            // Git says `BAD` of one that is lost.
            Err(_) => {
                let why = format!("it names {id}, which the repository does not hold");
                refuse!({ "ref": revision, "object": id }, "git.diff cannot read {revision}:./{path}: {why}")
            }
        },
        _ => Ok(Side::None),
    }
}
