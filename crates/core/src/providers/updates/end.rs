//! What an updater left: a newer release, the old one, or one that does not start and has to go.

use super::{
    npm, read, remember,
    run::{Job, said},
    words,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    providers::{find::unwrapped, newest},
    words::keep_end,
};
use host::{Child, Host, Output};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

/// How long an updater may take.
const LIMIT: Duration = Duration::from_secs(15 * 60);
/// How long it has to end by itself after that.
const GRACE: Duration = Duration::from_secs(5);
/// How much of what it says is kept: the end, which is where the reason is.
const WORDS: usize = 256 << 10;

/// Hears an updater to its end. What it did is seen from the agent, whatever it says itself.
pub async fn follow(app: &'static App, id: &str, job: &Job, child: Option<Child>) -> Result<()> {
    let name = &app.providers.get(id)?.name.clone();
    let mut heard = match child {
        Some(child) => hear(child, name, &job.label).await,
        None => Err(Error::Refused("Boite was closed before it was done".into())),
    };
    if let Some(package) = &job.package {
        match heard {
            Ok(_) => {
                if let Err(why) = starts(app, id, Some(package)).await {
                    return put_back(app, id, job, package, why).await;
                }
            }
            Err(error) => heard = Err(Error::Refused(whole_again(package, &said(error)))),
        }
    }
    let now = read::version(app, id).await;
    let is_newer = |now: &str| job.before.as_ref().is_some_and(|before| newest::is_newer(before, now));
    match (heard, now) {
        // It may have done it all, and failed at something else.
        (Err(_), Ok(now)) if is_newer(&now) => Ok(()),
        (Err(error), _) | (Ok(_), Err(error)) => Err(error),
        (Ok(words), Ok(now)) => {
            let is_behind = job.latest.as_ref().is_some_and(|latest| newest::is_newer(&now, latest));
            if job.before.as_ref() == Some(&now) && is_behind {
                let why = words::stuck(&words).map_or(String::new(), |why| format!(": {why}"));
                refuse!("{name} ran its updater and still reports {now}{why}");
            }
            Ok(())
        }
    }
}

/// Puts right what an npm left that was cut short, and tells of it.
fn whole_again(package: &npm::Package, why: &str) -> String {
    match package.put_back() {
        Ok(true) => format!("{why}; npm stopped halfway, and the copy that ran before was put back"),
        Ok(false) => why.into(),
        Err(error) => format!("{why}; putting back the copy npm moved aside failed: {error}"),
    }
}

/// The version of an agent that was just replaced, or why it does not start.
pub async fn starts(
    app: &'static App,
    id: &str,
    package: Option<&npm::Package>,
) -> std::result::Result<String, String> {
    let mut why = String::new();
    // The first start of a new program can be slow enough to fail.
    for _ in 0..2 {
        let version = match read::version(app, id).await {
            Ok(version) => version,
            Err(error) => {
                why = said(error);
                continue;
            }
        };
        let provider = app.providers.get(id).map_err(said)?;
        let program = provider.found.program.as_ref().map_or_else(String::new, |program| unwrapped(program.shown()));
        // Another copy that answers is not the one that was updated.
        match package {
            Some(package) if !package.has(&program) => {
                why = format!("the program that answers is not in {}", package.folder().display());
            }
            _ => return Ok(version),
        }
    }
    Err(why)
}

async fn put_back(app: &'static App, id: &str, job: &Job, package: &npm::Package, why: String) -> Result<()> {
    let name = app.providers.get(id)?.name.clone();
    let broken = format!("`{}` left {name} unable to start ({why})", job.label);
    let before = package.version.as_ref().or(job.before.as_ref());
    let back = async {
        let (Some(before), Some(npm)) = (before, host::locate("npm")) else { refuse!("there is no npm any more") };
        let call = package.install(&npm, before);
        let child = app.host.spawn(Host::new_child()?, call.spec(app));
        hear(child, &name, &call.label).await.map(drop)
    };
    undo(app, id, &broken, job.latest.as_deref(), before.map(String::as_str), back, Some(package)).await
}

/// Goes back to the release there was before one that does not start here, and tells of it. It always fails.
pub async fn undo(
    app: &'static App,
    id: &str,
    broken: &str,
    latest: Option<&str>,
    before: Option<&str>,
    back: impl Future<Output = Result<()>>,
    package: Option<&npm::Package>,
) -> Result<()> {
    app.write(|tx| remember(tx, id, |known| known.skipped = latest.map(String::from)).map(drop))?;
    let skips = format!("Boite skips {} until a newer release", latest.unwrap_or("it"));
    let why = match before {
        None => format!("{broken}, and Boite did not know the version to put back; {skips}"),
        Some(before) => match back.await {
            Err(error) => format!("{broken}, and putting back {before} failed: {}; {skips}", said(error)),
            Ok(()) => match starts(app, id, package).await {
                Err(why) => format!("{broken}, and {before} put back does not start either ({why}); {skips}"),
                Ok(now) => {
                    let reports = if now == before { String::new() } else { format!(", which reports {now}") };
                    refuse!("{broken}; Boite put back {before}{reports}; {skips}");
                }
            },
        },
    };
    read::forget(app, id).await?;
    Err(Error::Refused(why))
}

/// All that an updater says, once it ended well.
async fn hear(mut child: Child, name: &str, label: &str) -> Result<String> {
    let (mut output, mut errors, mut is_late) = (String::new(), String::new(), false);
    let mut until = Instant::now() + LIMIT;
    let done = loop {
        let Ok(heard) = timeout_at(until, child.next()).await else {
            is_late = true;
            child.kill(GRACE);
            until += LIMIT;
            continue;
        };
        let (bytes, of) = match heard {
            Output::Started { .. } => continue,
            Output::Wrote { bytes, .. } => (bytes, &mut output),
            Output::Errors(bytes) => (bytes, &mut errors),
            Output::Exited(exit) if exit.code == Some(0) => break Ok(()),
            Output::Exited(exit) => break Err(read::failed(label, exit.code, &output, &errors)),
            Output::Lost(why) => break Err(Error::Refused(why)),
        };
        *of += &String::from_utf8_lossy(&bytes);
        keep_end(of, WORDS);
    };
    child.forget();
    if is_late {
        return Err(read::late(label, name, LIMIT));
    }
    done.map(|()| format!("{output}\n{errors}"))
}
