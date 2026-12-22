//! The hooks of a person, for the settings: where each agent reads them, how many are there, and what an account of its
//! own misses. Each agent runs them by itself, and nothing here counts the runs.

use crate::{
    App,
    accounts::share,
    error::Result,
    providers::{HookSource, Provider},
    router::{Ctx, Routes},
};
use api::{
    Time,
    accounts::Account,
    hooks::{self, Format, Missed, Read, Shared, Source, Status},
};
use serde_json::Value;
use std::{
    env, fs, io,
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::LazyLock,
};
use tokio::task::spawn_blocking;

static SINCE: LazyLock<Time> = LazyLock::new(Time::now);

pub fn routes(routes: &mut Routes) {
    LazyLock::force(&SINCE);
    routes.call::<Read, _>(|Ctx { app, .. }, _| async move { spawn_blocking(move || status(app)).await? });
}

fn status(app: &'static App) -> Result<Status> {
    let accounts: Vec<Account> = app.read(|view| view.rows("ORDER BY rowid", []))?;
    let providers = app.providers.available().into_iter().map(|provider| {
        let runs_hooks = provider.can("hooks");
        let own = accounts.iter().filter(|account| runs_hooks && account.provider_id == provider.id);
        hooks::Provider {
            provider_id: provider.id.clone(),
            name: provider.name.clone(),
            runs_hooks,
            reports: false,
            sources: provider.hook_sources.iter().filter(|_| runs_hooks).map(|from| source(&provider, from)).collect(),
            accounts: own.filter_map(|account| shared(&provider, account)).collect(),
            runs: 0,
            blocked: 0,
            failed: 0,
            skipped: 0,
        }
    });
    Ok(Status { since: *SINCE, providers: providers.collect(), recent: [] })
}

fn shared(provider: &Provider, account: &Account) -> Option<Shared> {
    let missed = share::missed(provider, Path::new(account.isolation_dir.as_ref()?)).into_iter();
    let mut problems: Vec<_> =
        missed.map(|path| Missed { path, message: "This account has its own.".into() }).collect();
    if provider.shared.is_empty() {
        let message = format!("{} does not say what its accounts share, so this one has none.", provider.name);
        problems.push(Missed { path: String::new(), message });
    }
    Some(Shared { account_id: account.id, label: account.label.clone(), problems })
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
