//! The hooks of a person, for the settings: where each agent reads them, how many are there, what an account of its own
//! misses, and what came of those that ran. Each agent runs them by itself, and only some tell.

use crate::{
    App,
    accounts::share,
    error::Result,
    providers::{HookSource, Provider},
    router::{Ctx, Routes},
    store::Tx,
    words,
};
use agents::Protocol;
use api::{
    AccountId, ThreadId, Time,
    accounts::Account,
    hooks::{self, Changed, Counts, Format, Missed, Outcome, Ran, Read, Run, Shared, Source, Status},
    threads::Thread,
};
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs, io,
    path::{MAIN_SEPARATOR, Path, PathBuf},
};
use tokio::task::spawn_blocking;

/// How many runs that did not pass are kept, and how much of what each one said, in letters.
const KEPT: usize = 50;
const SAID: usize = 500;

/// What came of the hooks since this core started. It is in no journal: one that refuses every prompt shows in its
/// conversation, and this is the overview.
pub struct Ledger {
    since: Time,
    runs: Mutex<Runs>,
}

#[derive(Default)]
struct Runs {
    counts: HashMap<String, Counts>,
    recent: VecDeque<Run>,
    /// Those that an agent has and does not run. It says so each time it starts.
    skipped: HashSet<(String, AccountId, Ran)>,
}

impl Default for Ledger {
    fn default() -> Self {
        Self { since: Time::now(), runs: Mutex::default() }
    }
}

impl Runs {
    /// Whether there is something new to look at.
    fn count(&mut self, run: Run) -> bool {
        let counts = self.counts.entry(run.provider_id.clone()).or_default();
        counts.runs += u32::from(run.ran.outcome != Outcome::Skipped);
        match run.ran.outcome {
            Outcome::Ok => return false,
            Outcome::Blocked | Outcome::Stopped => counts.blocked += 1,
            Outcome::Failed => counts.failed += 1,
            Outcome::Skipped => {
                if !self.skipped.insert((run.provider_id.clone(), run.account_id, run.ran.clone())) {
                    return false;
                }
                counts.skipped += 1;
            }
        }
        self.recent.truncate(KEPT - 1);
        self.recent.push_front(run);
        true
    }
}

/// An agent tells what came of a hook in this conversation.
pub fn ran(tx: &mut Tx, thread_id: ThreadId, mut ran: Ran) -> Result<()> {
    let Thread { provider_id, account_id, .. } = tx.get(thread_id)?;
    let from = Path::new(&ran.name);
    if from.is_absolute() {
        ran.name = shown(from);
    }
    ran.message = ran.message.map(|said| words::start(said.trim(), SAID)).filter(|said| !said.is_empty());
    let is_news = tx.app.hooks.runs.lock().count(Run { at: tx.now, provider_id, account_id, thread_id, ran });
    if is_news {
        tx.emit(&Changed { at: tx.now });
    }
    Ok(())
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Read, _>(|Ctx { app, .. }, _| async move { spawn_blocking(move || status(app)).await? });
}

fn status(app: &'static App) -> Result<Status> {
    let accounts: Vec<Account> = app.read(|view| view.rows("ORDER BY rowid", []))?;
    let (counts, recent) = {
        let runs = app.hooks.runs.lock();
        (runs.counts.clone(), runs.recent.iter().cloned().collect())
    };
    let providers = app.providers.available().into_iter().map(|provider| {
        let runs_hooks = provider.can("hooks");
        let own = accounts.iter().filter(|account| runs_hooks && account.provider_id == provider.id);
        let accounts = own.filter_map(|account| shared(app, &provider, account).transpose()).collect::<Result<_>>()?;
        Ok(hooks::Provider {
            provider_id: provider.id.clone(),
            name: provider.name.clone(),
            runs_hooks,
            reports: runs_hooks
                && matches!(provider.protocol, Some(Protocol::Claude | Protocol::Codex | Protocol::Dsh)),
            sources: provider.hook_sources.iter().filter(|_| runs_hooks).map(|from| source(&provider, from)).collect(),
            accounts,
            counts: counts.get(&provider.id).copied().unwrap_or_default(),
        })
    });
    Ok(Status { since: app.hooks.since, providers: providers.collect::<Result<_>>()?, recent })
}

/// Brought up to date for this, as at the start of its agent: two accounts can share the files this writes.
fn shared(app: &'static App, provider: &Provider, account: &Account) -> Result<Option<Shared>> {
    let Some(folder) = &account.isolation_dir else { return Ok(None) };
    let problems = if provider.shared.is_empty() {
        let message =
            format!("{} does not say what a separate account shares, so it runs none of your hooks", provider.name);
        vec![Missed { path: String::new(), message }]
    } else {
        app.write(|_| Ok(share::prepare(provider, Path::new(folder))))?
    };
    Ok(Some(Shared { account_id: account.id, label: account.label.clone(), problems }))
}

fn source(provider: &Provider, HookSource { variable, path, format }: &HookSource) -> Source {
    let (home, inside) = match variable {
        Some(variable) => (share::home(provider, variable), &**path),
        None => (env::home_dir(), path.strip_prefix("~/").unwrap_or(path)),
    };
    let Some(home) = home else {
        let error = format!("Boite does not know where {} is.", variable.as_deref().unwrap_or("~"));
        return Source { path: path.clone(), format: *format, count: None, error: Some(error) };
    };
    let whole = home.join(inside);
    match count(&whole, *format) {
        Ok(count) => Source { path: shown(&whole), format: *format, count, error: None },
        Err((at, error)) => Source { path: shown(&at), format: *format, count: None, error: Some(error) },
    }
}

/// A path as a person reads it.
fn shown(path: &Path) -> String {
    let inside = env::home_dir().and_then(|home| Some(Path::new("~").join(path.strip_prefix(home).ok()?)));
    inside.as_deref().unwrap_or(path).to_string_lossy().replace(MAIN_SEPARATOR, "/")
}

/// `None` where there is nothing. A fault comes with the file that has it.
fn count(path: &Path, format: Format) -> Result<Option<usize>, (PathBuf, String)> {
    let wrong = |error: io::Error| (path.to_path_buf(), error.to_string());
    let Ok(about) = fs::metadata(path) else { return Ok(None) };
    let inside = || -> io::Result<Vec<PathBuf>> { fs::read_dir(path)?.map(|entry| Ok(entry?.path())).collect() };
    let files = match format {
        Format::Modules => return Ok(Some(inside().map_err(wrong)?.iter().filter(|entry| is_module(entry)).count())),
        Format::Events if about.is_dir() => {
            let mut files = inside().map_err(wrong)?;
            files.retain(|file| extension(file) == "json");
            files.sort();
            files
        }
        Format::Events => vec![path.to_path_buf()],
    };
    let counts = files.into_iter().map(|file| {
        let read = fs::read(&file).map_err(|error| error.to_string());
        let read = read
            .and_then(|text| serde_json::from_slice(&text).map_err(|error| format!("This is not valid JSON: {error}")));
        read.map(|value| events(&value)).map_err(|error| (file, error))
    });
    counts.sum::<Result<_, _>>().map(Some)
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// A script, or the folder of a package.
fn is_module(path: &Path) -> bool {
    let is_hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    !is_hidden && (path.is_dir() || ["js", "cjs", "mjs", "ts", "cts", "mts"].contains(&&*extension(path)))
}

/// Each event has groups, and each group its hooks, or is one.
fn events(value: &Value) -> usize {
    let events = value["hooks"].as_object().into_iter().flat_map(|events| events.values());
    let groups = events.filter_map(Value::as_array).flatten();
    groups.map(|group| group["hooks"].as_array().map_or(1, Vec::len)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_did_not_pass_is_kept_and_a_skipped_one_counts_once() {
        let (account_id, thread_id) = (AccountId::new(), ThreadId::new());
        let run = |outcome, name: &str| {
            let ran = Ran { event: "Stop".into(), name: name.into(), outcome, message: None };
            Run { at: Time::now(), provider_id: "claude".into(), account_id, thread_id, ran }
        };
        let mut runs = Runs::default();
        assert!(!runs.count(run(Outcome::Ok, "a")));
        assert!(runs.count(run(Outcome::Skipped, "a")) && !runs.count(run(Outcome::Skipped, "a")));
        assert!(runs.count(run(Outcome::Stopped, "b")));
        assert_eq!(runs.counts["claude"], Counts { runs: 2, blocked: 1, failed: 0, skipped: 1 });
        for _ in 0..KEPT {
            runs.count(run(Outcome::Failed, "last"));
        }
        assert_eq!((runs.recent.len(), &*runs.recent[KEPT - 1].ran.name), (KEPT, "last"));
    }
}
