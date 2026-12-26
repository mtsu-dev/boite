//! The folder on several machines: git brings in what others committed and sends what was committed here. Boite commits
//! nothing, merges nothing and forces nothing. Whatever needs a choice is left to the person.

use super::{Config, KNOWN, Known, config, relink};
use crate::{
    App,
    error::{Result, log, refuse},
    git::{self, Git},
    logs::story,
    store::Tx,
    timers::{self, Timer},
};
use api::{git::GitStatus, logs::Level};
use serde_json::Value;
use std::{path::Path, time::Duration};

/// Pulls, and pushes when somebody asked for both.
pub async fn run(app: &'static App, push: bool) -> Result<()> {
    let _alone = app.brain.alone.lock().await;
    let config = app.read(|view| config(view))?;
    let Some(path) = config.path.as_ref().map(Path::new).filter(|path| path.join(".git").exists()) else {
        refuse!({ "says": "brain-checkout" }, "The brain has to be the root of a Git checkout to synchronize.");
    };
    let git = Git::at(path);
    let (before, head) = look(&git, path).await?;
    if !before.changes.is_empty() {
        refuse!(
            { "says": "brain-changes" },
            "Brain has local file changes. Commit or resolve them before synchronizing; Boite leaves them untouched."
        );
    }
    let (Some(branch), Some(_)) = (&before.branch, &before.upstream) else {
        refuse!("Brain needs a local branch with a commit and a configured Git upstream");
    };
    let remote = git.line(["config", "--get", &format!("branch.{branch}.remote")]).await?;
    let merge = git.line(["config", "--get", &format!("branch.{branch}.merge")]).await?;
    if remote.starts_with('-') || !merge.starts_with("refs/heads/") {
        refuse!("Brain upstream must name a remote branch");
    }
    reach(&git, ["fetch", "--no-tags", "--", &remote]).await?;
    let (now, still) = look(&git, path).await?;
    if (&now.branch, &now.upstream, &still) != (&before.branch, &before.upstream, &head) {
        refuse!(
            { "says": "brain-moved" },
            "Brain branch, upstream or HEAD changed during synchronization. Retry from the intended branch."
        );
    }
    if !now.changes.is_empty() || now.ahead > 0 && now.behind > 0 {
        refuse!(
            { "says": "brain-diverged" },
            "Brain has local changes or diverging commits. Resolve them before synchronizing; Boite does not merge \
             conflicts."
        );
    }
    if now.behind > 0 {
        git.run(["merge", "--ff-only", "@{upstream}"]).await?;
    }
    if push && now.ahead > 0 {
        // The commit that was looked at, whatever is checked out meanwhile.
        reach(&git, ["push", "--", &remote, &format!("{head}:{merge}")]).await?;
    }
    app.write(|tx| {
        let known: Known = tx.document(KNOWN)?;
        tx.put_document(KNOWN, &Known { last_sync: Some(tx.now), pull_error: None, ..known })?;
        // Its skills may be others.
        tx.emit(&config);
        Ok(())
    })?;
    relink(app).await
}

async fn look(git: &Git, path: &Path) -> Result<(GitStatus, String)> {
    Ok((git::look(path).await?, git.line(["rev-parse", "HEAD"]).await?))
}

/// Has git talk to the other side. What it says of a failure may hold the password of an address.
async fn reach<const N: usize>(git: &Git, args: [&str; N]) -> Result<()> {
    if !git.finish(args, &[]).await?.status.success() {
        let what = args[0];
        refuse!(
            { "says": "brain-git", "what": what },
            "Git could not {what}. Check the upstream of the brain and how git signs in on this machine."
        );
    }
    Ok(())
}

/// Pulls without being asked. The page of the brain says why when it fails.
pub async fn pull(app: &'static App) {
    let Err(error) = run(app, false).await else { return };
    let why = error.problem().message;
    let message = format!("Brain automatic pull failed: {why}");
    story::told(Level::Warn, "brain", "brain.sync-failed", message, Value::Null);
    let kept = app.write(|tx| {
        let known: Known = tx.document(KNOWN)?;
        tx.put_document(KNOWN, &Known { pull_error: Some(why), ..known })
    });
    if let Err(error) = kept {
        log!("brain: {error:?}");
    }
}

pub fn due(tx: &mut Tx) -> Result<()> {
    tx.then(|app| drop(host::task::spawn(pull(app))));
    let config = config(tx)?;
    schedule(tx, &config)
}

pub fn schedule(tx: &mut Tx, config: &Config) -> Result<()> {
    let pause = config.auto_pull.filter(|_| config.path.is_some()).map_or(0, |pull| pull.interval_minutes);
    match pause {
        0 => timers::unset(tx, &Timer::Brain),
        minutes => timers::set(tx, &Timer::Brain, tx.now + Duration::from_secs(60) * minutes),
    }
}
