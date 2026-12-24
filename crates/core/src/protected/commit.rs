//! Committing what a bound conversation made, on the branch it was given.
//!
//! Git runs outside of the room, so nothing of what the project says about it is believed: no hook, no monitor, no
//! filter. Only files that [came out of the room](super::publish) are committed, and only as they came out.

use super::copy::{identity, plain};
use crate::{
    App,
    error::{Result, refuse},
    git::{Git, records},
    store::Document,
};
use api::ThreadId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// What came out of the room and is in no commit yet: each file as it was then, or nothing for one that was removed.
#[derive(Default, Serialize, Deserialize)]
pub struct Published(BTreeMap<String, Option<String>>);

impl Document for Published {
    const NAME: &'static str = "published";
    type Id = ThreadId;
}

fn now(checkout: &Path, path: &str) -> Option<String> {
    let real = checkout.join(path);
    let look = host::look(&real).ok()?;
    // A link on the way there leads to another file, whatever it is.
    Some(identity(&plain(&real)?, &look))
}

/// Remembers what was brought into a project.
pub fn note(app: &'static App, thread: ThreadId, checkout: &Path, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    app.write(|tx| {
        let mut published = Published::of(tx, thread)?;
        published.0.extend(paths.iter().map(|path| (path.clone(), now(checkout, path))));
        published.put(tx, thread)
    })
}

/// Commits it, and gives the last commit of the branch. `still` says whether the conversation still may.
pub async fn commit(
    app: &'static App,
    thread: ThreadId,
    checkout: &Path,
    branch: &str,
    message: &str,
    still: impl Fn() -> Result<()>,
) -> Result<String> {
    let git = Git::at(checkout);
    if git.ask(["symbolic-ref", "--short", "HEAD"]).await?.as_deref() != Some(branch) {
        refuse!("execution.commit: captured branch changed");
    }
    let published = app.read(|view| Published::of(view, thread))?;
    let is_same = || published.0.iter().all(|(path, then)| now(checkout, path) == *then);
    let check = || {
        still()?;
        if !is_same() {
            refuse!("execution.commit: validated output changed before commit");
        }
        Ok(())
    };
    check()?;
    let off = no_filters(&git.run(["config", "--null", "--name-only", "--list"]).await?);
    let with = |args: &[&str]| off.iter().cloned().chain(args.iter().map(ToString::to_string)).collect::<Vec<_>>();
    if git.ask(with(&["diff", "--cached", "--quiet", "--no-ext-diff", "--no-textconv"])).await?.is_none() {
        refuse!("compute.git: diff could not verify the captured repository or commit");
    }
    let known: Vec<_> = published.0.keys().map(String::as_str).collect();
    let mut kept = BTreeSet::new();
    if !known.is_empty() {
        let list = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"];
        let listed = git.run(with(&[&list[..], &known].concat())).await?;
        kept.extend(records(&listed).map(|path| String::from_utf8_lossy(path).into_owned()));
    }
    if !kept.is_empty() {
        let kept: Vec<_> = kept.iter().map(String::as_str).collect();
        git.run(with(&[&["add", "-A", "--"][..], &kept].concat())).await?;
        let made = match check() {
            Ok(()) => git.run(with(&["-c", "commit.gpgsign=false", "commit", "-m", message])).await,
            Err(error) => Err(error),
        };
        if made.is_err() {
            // What stays in the index would have every later commit refused.
            let _ = git.run(with(&[&["reset", "--quiet", "--"][..], &kept].concat())).await;
        }
        made?;
        app.write(|tx| Published::forget(tx, thread))?;
    }
    git.line(["rev-parse", "--verify", "HEAD^{commit}"]).await
}

/// The programs a repository has its files go through, each of them turned off. `keys` names all that is set.
pub fn no_filters(keys: &[u8]) -> Vec<String> {
    let driver = |key: &[u8]| {
        let key = String::from_utf8_lossy(key).into_owned();
        let (driver, what) = key.rsplit_once('.')?;
        let is_filter = driver.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("filter."));
        let known = ["process", "smudge", "clean", "required"];
        (is_filter && known.contains(&&*what.to_ascii_lowercase())).then(|| driver.to_string())
    };
    let drivers: BTreeSet<String> = records(keys).filter_map(driver).collect();
    let off = |driver: String| {
        let set = [("process", ""), ("smudge", ""), ("clean", ""), ("required", "false")];
        set.map(|(what, to)| ["-c".to_string(), format!("{driver}.{what}={to}")]).concat()
    };
    drivers.into_iter().flat_map(off).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_filter_of_a_repository_runs() {
        let keys = b"core.bare\0filter.lfs.clean\0filter.lfs.required\0filter.a.b.smudge\0remote.filter.url\0";
        let off = no_filters(keys);
        assert_eq!(off.len(), 16);
        assert_eq!(off[..4], ["-c", "filter.a.b.process=", "-c", "filter.a.b.smudge="]);
        assert_eq!(off[14..], ["-c", "filter.lfs.required=false"]);
    }
}
