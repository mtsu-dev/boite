//! Updating an agent that the person installed, in its place: with the npm that installed it, or else with the
//! agent's own updater.
//!
//! The updater belongs to the host, so it goes on when the core restarts, and the next core sees its end.

use super::{Doing, KNOWN, Known, known, latest, note, tell};
use crate::{
    App,
    accounts::logins::plain,
    error::{Error, Result, log, refuse},
    policy,
    providers::{Provider, find::Program, learn, newest, reload},
    turns::{self, Update},
};
use api::{installs::Phase, policy::Rule};
use host::{Child, ChildId, Host, Output, Spec, Status};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, hash_map::Entry},
    path::Path,
    pin::pin,
    sync::Arc,
    time::Duration,
};
use tokio::{
    task::spawn_blocking,
    time::{Instant, timeout_at},
};

/// How long a turn stands still for others to stop.
const STILL: Duration = Duration::from_secs(15 * 60);
/// How long an updater may take.
const LIMIT: Duration = Duration::from_secs(15 * 60);
/// How long it has to end by itself after that.
const GRACE: Duration = Duration::from_secs(5);
/// How much of what it says is kept: the end, which is where the reason is.
const WORDS: usize = 64 << 10;

/// An updater at work, and what it was started for.
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    child: ChildId,
    /// The version there was, and the one there should be. `None` when the agent would not say.
    before: Option<String>,
    latest: Option<String>,
    package: Option<Package>,
}

/// What npm installed, for every project of this machine.
#[derive(Clone, Serialize, Deserialize)]
struct Package {
    name: String,
    npm: String,
    /// The folder npm installed it in.
    prefix: String,
}

/// Nothing of the agent starts from here on, until [`finish`].
pub fn begin(app: &'static App, provider: &Arc<Provider>) -> Result<()> {
    let threads = app.read(|view| turns::working(view, &provider.id))?;
    match app.providers.doing.lock().entry(provider.id.clone()) {
        Entry::Occupied(doing) if *doing.get() != Doing::Checking => {
            refuse!("{} is being updated already.", provider.name)
        }
        entry => drop(entry.insert_entry(Doing::Waiting { threads, late: false })),
    }
    app.write(|tx| note(tx, &provider.id, |known| known.waits = true))?;
    go(app, provider.id.clone());
    Ok(())
}

fn go(app: &'static App, id: String) {
    tokio::spawn(async move {
        let done = async {
            let (job, child) = start(app, &id).await?;
            follow(app, &id, &job, Some(child)).await
        };
        let done = done.await;
        finish(app, &id, done);
    });
}

/// Goes on with the updates that waited when the last core ended. [`recover`] held their agents.
pub fn resume(app: &'static App) {
    let doing = app.providers.doing.lock();
    doing.iter().filter(|(_, doing)| matches!(doing, Doing::Waiting { .. })).for_each(|(id, _)| go(app, id.clone()));
}

/// Goes on with the updaters that the last core left, and gives back the survivors that are none.
pub fn recover(app: &'static App, mut survivors: Vec<Status>) -> Result<Vec<Status>> {
    let all: BTreeMap<String, Known> = app.read(|view| view.document(KNOWN))?;
    for (id, known) in all {
        let Some(job) = known.job else {
            if known.waits {
                app.providers.doing.lock().insert(id, Doing::Waiting { threads: vec![], late: false });
            }
            continue;
        };
        let at = survivors.iter().position(|status| status.child == job.child);
        let child = at.map(|at| app.host.adopt(job.child, 0, survivors.swap_remove(at).received));
        app.providers.doing.lock().insert(id.clone(), Doing::Updating);
        tokio::spawn(async move {
            let done = follow(app, &id, &job, child).await;
            finish(app, &id, done);
        });
    }
    Ok(survivors)
}

fn finish(app: &'static App, id: &str, done: Result<()>) {
    let failed = done.err().map(|error| match error {
        Error::Internal(error) => format!("The update did not work: {error:#}. Try again."),
        other => other.problem().message,
    });
    app.providers.doing.lock().remove(id);
    let now = app.providers.get(id).ok().and_then(|provider| provider.found.version.as_ref()?.text.clone());
    let told = app.write(|tx| {
        let before = known(tx, id)?.job.and_then(|job| job.before);
        let update = match failed {
            Some(_) => Update::Failed,
            None => Update::Done(now.as_deref().filter(|now| before.as_deref() != Some(*now))),
        };
        note(tx, id, |known| {
            (known.waits, known.job) = (false, None);
            known.failed = failed.map(|why| (Phase::Install, why));
        })?;
        turns::unpause(tx, id, update)?;
        turns::begin_waiting(tx)
    });
    if let Err(error) = told {
        log!("the update of {id}: {error:?}");
    }
    app.providers.ended.notify_waiters();
}

/// Waits until nothing of an agent runs. Turns that stood still for long enough go on first.
async fn until_free(app: &'static App, id: &str) -> Result<()> {
    let mut since = None;
    loop {
        // Before looking, so that what ends right after is heard.
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        let late = since.is_some_and(|since: Instant| since.elapsed() >= STILL);
        let (threads, all, is_still) = app.write(|tx| {
            if late {
                turns::unpause(tx, id, Update::Late)?;
            }
            Ok((turns::working(tx, id)?, turns::let_go(tx, id)?, !turns::paused(tx, id)?.is_empty()))
        })?;
        if threads.is_empty() && all == 0 {
            return Ok(());
        }
        app.providers.doing.lock().insert(id.into(), Doing::Waiting { threads, late });
        tell(app)?;
        if is_still {
            since.get_or_insert_with(Instant::now);
        }
        match since.filter(|_| !late) {
            Some(since) => drop(timeout_at(since + STILL, ended).await),
            None => ended.await,
        }
    }
}

/// Starts the updater of an agent once nothing of it runs.
async fn start(app: &'static App, id: &str) -> Result<(Job, Child)> {
    until_free(app, id).await?;
    policy::check(Rule::UpdatesAgents)?;
    app.providers.doing.lock().insert(id.into(), Doing::Updating);
    let provider = app.providers.get(id)?;
    let latest = match app.read(|view| known(view, id))?.latest {
        Some(latest) => Some(latest),
        None => latest(app, &provider).await?,
    };
    let program = provider.installed()?;
    let package = latest.as_ref().and_then(|_| package(program, provider.profile.update.latest_npm.as_deref()?));
    let spec = match (&package, &latest) {
        (Some(package), Some(latest)) => package.install(latest),
        _ => {
            let args = program.script.iter().chain(&provider.profile.update.args).cloned().collect();
            Spec { program: program.path.clone(), args, ..Spec::default() }
        }
    };
    let before = provider.found.version.as_ref().and_then(|version| version.text.clone());
    let job = Job { child: Host::new_child()?, before, latest, package };
    app.write(|tx| {
        note(tx, id, |known| {
            (known.waits, known.failed) = (false, None);
            known.job = Some(job.clone());
        })
    })?;
    let child = app.host.spawn(job.child, at_home(app, spec));
    Ok((job, child))
}

/// Hears an updater to its end. What it did is seen from the agent, whatever it says itself.
async fn follow(app: &'static App, id: &str, job: &Job, child: Option<Child>) -> Result<()> {
    let name = &app.providers.get(id)?.name;
    let (well, words) = match child {
        Some(child) => hear(child).await,
        None => (false, "Boite was closed before it was done".into()),
    };
    let now = version(app, id).await?;
    match (&job.before, now) {
        (None, _) if well => Ok(()),
        (before, Some(now)) => {
            let is_last = job.latest.as_ref().is_none_or(|latest| !newest::is_newer(&now, latest));
            if before.as_ref().is_some_and(|before| *before != now) || well && is_last {
                return Ok(());
            }
            refuse!("{name} is still at {now}. Its updater says: {words}")
        }
        (None, None) => refuse!("{name} was not updated. Its updater says: {words}"),
        (Some(before), None) => {
            let Some((package, latest)) = job.package.as_ref().zip(job.latest.as_ref()) else {
                refuse!("{name} does not start since its update. Install it again. Its updater says: {words}")
            };
            app.write(|tx| note(tx, id, |known| known.skipped = Some(latest.clone())))?;
            let (_, words) = hear(app.host.spawn(Host::new_child()?, at_home(app, package.install(before)))).await;
            if version(app, id).await?.is_some() {
                refuse!("{name} {latest} does not start on this machine. Boite put {before} back, and skips {latest}.")
            }
            let again = format!("npm install -g {}", package.name);
            refuse!("Neither {name} {latest} nor {before} starts. Install it by hand with `{again}`. npm says: {words}")
        }
    }
}

/// Whether an updater ended well, and the line of it that matters.
async fn hear(mut child: Child) -> (bool, String) {
    let (mut words, mut until) = (vec![], Instant::now() + LIMIT);
    let well = loop {
        let Ok(output) = timeout_at(until, child.next()).await else {
            words.extend(b"\nerror: it took too long\n");
            child.kill(GRACE);
            until += LIMIT;
            continue;
        };
        match output {
            Output::Started { .. } => {}
            Output::Wrote { bytes, .. } | Output::Errors(bytes) => {
                words.extend(&bytes);
                words.drain(..words.len().saturating_sub(WORDS));
            }
            Output::Exited(exit) => break exit.code == Some(0),
            Output::Lost(why) => {
                words.extend(why.bytes());
                break false;
            }
        }
    };
    child.forget();
    (well, reason(&plain(&String::from_utf8_lossy(&words))))
}

/// The line that says why: the first that names an error, else the last that sounds like one, else the last.
fn reason(words: &str) -> String {
    let has = |line: &str, some: &[&str]| some.iter().any(|word| line.to_lowercase().contains(word));
    let lines = words.lines().map(|line| line.trim_matches(|letter: char| !letter.is_alphanumeric()));
    let lines: Vec<&str> = lines.filter(|line| !line.is_empty() && !line.eq_ignore_ascii_case("done")).collect();
    let named = ["error:", "could not", "cannot", "unable to", "denied", "not permitted"];
    let sounds = ["fail", "error", "skipped", "unknown"];
    let line = lines.iter().find(|line| has(line, &named));
    let line = line.or_else(|| lines.iter().rfind(|line| has(line, &sounds))).or(lines.last());
    line.map_or("nothing".into(), |line| line.chars().take(300).collect())
}

/// The version the agent says it is now, `None` when it does not start.
async fn version(app: &'static App, id: &str) -> Result<Option<String>> {
    // The first start of a new program can be slow enough to fail.
    for _ in 0..2 {
        spawn_blocking(move || reload(app)).await??;
        learn(app, app.providers.get(id)?.asks().into_iter().collect()).await?;
        if let Some(version) = app.providers.get(id)?.found.version.as_ref().and_then(|version| version.text.clone()) {
            return Ok(Some(version));
        }
    }
    Ok(None)
}

/// Updaters look at the folder they start in: this one has no project.
fn at_home(app: &App, spec: Spec) -> Spec {
    Spec { cwd: app.dir.to_string_lossy().into_owned(), ..spec }
}

/// The package a program is part of, when it is `name` and npm installed it for every project.
fn package(program: &Program, name: &str) -> Option<Package> {
    let real = Path::new(program.shown()).canonicalize().ok()?;
    // `<prefix>/lib/node_modules/<name>/...`, without `lib` on Windows.
    let packages =
        real.ancestors().find(|folder| folder.ends_with("node_modules") && real.starts_with(folder.join(name)))?;
    let above = packages.parent()?;
    let prefix = if above.ends_with("lib") { above.parent()? } else { above };
    // Those of pnpm and Bun look alike, and are theirs to update.
    let is_npm = above.ends_with("lib") || above.join("npm.cmd").is_file() || above.ends_with("npm");
    // npm does not take the long form that Windows gives a real path.
    let text = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    is_npm.then_some(Package { name: name.into(), npm: text(&host::locate("npm")?), prefix: text(prefix) })
}

impl Package {
    fn install(&self, version: &str) -> Spec {
        Spec {
            program: self.npm.clone(),
            // Newer ones run the scripts of a package only if they are told to, and some agents need theirs.
            args: vec![
                "install".into(),
                "-g".into(),
                format!("--allow-scripts={}", self.name),
                format!("{}@{version}", self.name),
            ],
            env: vec![("npm_config_prefix".into(), Some(self.prefix.clone()))],
            ..Spec::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_that_says_why_is_found() {
        let npm = "npm error code EACCES\nnpm error path /usr/lib\nnpm error Error: EACCES: permission denied, mkdir\n\
                   npm error A complete log of this run can be found in: /x";
        let cases = [
            (npm, "npm error Error: EACCES: permission denied, mkdir"),
            ("\u{25a0}  Upgrade failed\n\u{2502}\n\u{2514}  Done\n", "Upgrade failed"),
            ("Checking for updates\nAlready up to date.\n", "Already up to date"),
            ("", "nothing"),
        ];
        for (words, expected) in cases {
            assert_eq!(reason(words), expected);
        }
    }
}
