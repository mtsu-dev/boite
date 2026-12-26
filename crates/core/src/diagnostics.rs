//! What Boite makes of its [log](crate::logs) when something went wrong: what the problems are, a file a developer can
//! solve them from, and the issue it goes with. All of it passes through the [`Veil`] first.

mod causes;
mod issue;
mod summary;

use crate::{
    App, Caller,
    disk::{write_private, write_whole},
    error::{Error, Result, log, refuse},
    hub::ClientId,
    logs::{self, story},
    router::{Ctx, Routes},
    settings::settings,
    store::View,
    threads, tickets,
    veil::{Veil, clean},
};
use api::{
    Audience, ThreadId, Time,
    logs::{
        Environment, Export, ExportFile, ExportParams, Exported, ExportedFile, Issue, Level, Logs, LogsParams,
        NoChoice, Origin, Query, Read, Record, Report, ReportParams, Reported, Scope, Summarize, Summary,
        SummaryParams,
    },
    threads::Thread,
    trace::Vigil,
};
use host::task::spawn_blocking;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::{self, File},
    io::{self, Read as _, Seek, SeekFrom},
    mem::replace,
    path::Path,
    sync::Arc,
};
use summary::Told;

/// How many lines an export has.
const MOST: usize = 20_000;
/// How much of a file that is no log goes with them.
const END: u64 = 64 << 10;
/// How many exports stay in the folder of the log.
const KEPT: usize = 10;
/// How many lines a client may send in a minute: what it says must not push out what the core says.
const A_MINUTE: usize = 300;

pub fn routes(routes: &mut Routes) {
    routes.call::<Read, _>(read);
    routes.call::<Logs, _>(lines);
    routes.call::<Summarize, _>(|ctx, asked| async move { Ok(Told::of(ctx, asked, None, MOST).await?.summary) });
    routes.call::<Export, _>(export);
    routes.call::<ExportFile, _>(|ctx, NoChoice {}| async move {
        let Exported { name, bytes, path, .. } = export(ctx, ExportParams::default()).await?;
        let Some(path) = path else {
            refuse!({ "says": "report-unsaved" }, "The report could not be saved on this machine.")
        };
        Ok(ExportedFile { name, bytes, url: tickets::open(ctx.app, path.into(), "text/plain; charset=utf-8") })
    });
    routes.call::<Issue, _>(issue::issue);
    routes.call::<Report, _>(report);
}

fn between(limit: Option<usize>, usual: usize, most: usize) -> Result<usize> {
    let limit = limit.unwrap_or(usual);
    if !(1..=most).contains(&limit) {
        return Err(Error::Invalid(format!("limit: expected an integer from 1 to {most}")));
    }
    Ok(limit)
}

/// Whether a text is anywhere in a line. `text` is in small letters.
fn says(record: &Record, text: &str) -> bool {
    let line = &record.line;
    let names = [&line.message, &line.source, &line.event].into_iter().chain(&record.provider_id).chain(&record.model);
    let facts = line.data.iter().flat_map(|data| data.values()).map(ToString::to_string);
    names.map(|name| name.to_lowercase()).chain(facts.map(|fact| fact.to_lowercase())).any(|it| it.contains(text))
}

async fn read(ctx: Ctx, asked: Query) -> Result<Vec<Record>> {
    let limit = between(asked.limit, 100, 1000)?;
    let veil = if asked.anonymize == Some(true) { Some(ctx.app.read(|view| Veil::new(ctx.app, view))?) } else { None };
    let search = asked.search.map(|text| text.to_lowercase());
    let wanted = move |record: &Record| {
        let line = &record.line;
        asked.thread_id.is_none_or(|thread| line.thread_id == Some(thread))
            && asked.turn_id.is_none_or(|turn| line.turn_id == Some(turn))
            && asked.level.is_none_or(|level| line.level == level)
            && asked.min_level.is_none_or(|level| line.level >= level)
            && asked.origin.is_none_or(|origin| record.origin == origin)
            && asked.source.as_ref().is_none_or(|source| line.source == *source)
            && asked.until.is_none_or(|until| line.at <= until)
            && search.as_ref().is_none_or(|text| says(record, text))
    };
    let found = logs::read(asked.since.unwrap_or_default(), limit, wanted).await.into_iter().map(Arc::unwrap_or_clone);
    Ok(match veil {
        Some(veil) => found.map(|record| veil.record(record)).collect(),
        None => found.collect(),
    })
}

/// Whose lines a caller has: those of a conversation and of the ones it started, or of all of them.
fn reach(view: &View, caller: Caller, asked: Option<ThreadId>) -> Result<Option<HashSet<ThreadId>>> {
    if let Caller::Agent(own) = caller {
        if !settings(view)?.agent_log_access {
            refuse!("The owner of this machine does not let agents read its log (Settings > Diagnostics).");
        }
        if asked != Some(own) {
            refuse!("An agent reads the log for its own conversation: threadId says which.");
        }
    }
    asked.map(|thread| Ok(threads::family(view, thread)?.into_iter().collect())).transpose()
}

async fn lines(ctx: Ctx, asked: LogsParams) -> Result<Vec<Record>> {
    let limit = between(asked.limit, 100, 500)?;
    let (veil, family) =
        ctx.app.read(|view| Ok((Veil::new(ctx.app, view)?, reach(view, ctx.caller, asked.thread_id)?)))?;
    if asked.scope == Scope::Thread && family.is_none() {
        return Err(Error::Invalid("scope thread: expected a threadId".into()));
    }
    let search = asked.search.map(|text| text.to_lowercase());
    let wanted = move |record: &Record| {
        let is_near = match (&family, record.line.thread_id) {
            (Some(family), Some(thread)) => family.contains(&thread),
            (Some(_), None) => asked.scope == Scope::App,
            (None, _) => true,
        };
        is_near
            && asked.min_level.is_none_or(|level| record.line.level >= level)
            && asked.origin.is_none_or(|origin| record.origin == origin)
            && search.as_ref().is_none_or(|text| says(record, text))
    };
    let found = logs::read(asked.since.unwrap_or_default(), limit, wanted).await;
    Ok(found.into_iter().map(|record| veil.record(Arc::unwrap_or_clone(record))).collect())
}

async fn export(ctx: Ctx, asked: ExportParams) -> Result<Exported> {
    let limit = between(asked.limit, MOST, MOST)?;
    let span = SummaryParams { thread_id: asked.thread_id, since: asked.since };
    let Told { records, summary, veil } = Told::of(ctx, span, asked.focus_thread_id, limit).await?;
    let app = ctx.app;
    let is_agent = ctx.caller.is_agent();
    let exported = spawn_blocking(move || {
        // They name any conversation.
        let ends = if is_agent { vec![] } else { ends(app, &veil) };
        let text = report_of(&summary, app.wake.vigil(), &ends, &records);
        let stamp = Time::now().precise().replace(['-', ':', '.', 'Z'], "").replace(' ', "-");
        let name = format!("boite-diagnostics-{stamp}.txt");
        let mut path = logs::folder(app).join("exports").join(&name);
        let mut saved = write_whole(&path, &text).and_then(|()| forget_old(app));
        if let Err(error) = &saved {
            log!("the report could not be saved: {error}");
            // Whoever is far from this machine still gets it, and one with a full disk is one to read of.
            path = env::temp_dir().join(&name);
            saved = write_private(&path, text.as_bytes());
        }
        let path = saved.is_ok().then(|| path.to_string_lossy().into_owned()).filter(|_| !is_agent);
        Exported { name, path, bytes: text.len(), records: records.len(), text, summary }
    });
    Ok(exported.await?)
}

fn forget_old(app: &App) -> io::Result<()> {
    let files = fs::read_dir(logs::folder(app).join("exports"))?;
    // Their names begin with their time.
    let mut files: Vec<_> = files.filter_map(|file| Some(file.ok()?.path())).collect();
    files.sort();
    files.iter().rev().skip(KEPT).try_for_each(fs::remove_file)
}

/// The ends of the files that the desktop app keeps: what this core said while it had no log, and what kept the app
/// from starting.
fn ends(app: &App, veil: &Veil) -> Vec<String> {
    let mut lines = vec![];
    for name in ["core-output.log", "shell-error.log"] {
        let Ok(text) = end_of(&app.dir.join(name)) else { continue };
        lines.push(format!("\n## {name} (its end)"));
        // The words of an agent stay here, as in the log itself.
        let is_told = |line: &&str| !line.contains(story::PRINTED);
        lines.extend(text.lines().filter(is_told).map(|line| veil.text(&clean(line, 4096))));
    }
    lines
}

fn end_of(file: &Path) -> io::Result<String> {
    let mut file = File::open(file)?;
    let start = file.metadata()?.len().saturating_sub(END);
    file.seek(SeekFrom::Start(start))?;
    let mut text = vec![];
    file.read_to_end(&mut text)?;
    let text = String::from_utf8_lossy(&text);
    // The first line of a piece may have lost its beginning.
    Ok(if start > 0 { text.split_once('\n').unwrap_or_default().1.into() } else { text.into() })
}

/// The file a developer reads, under the titles that it always had.
fn report_of(summary: &Summary, vigil: Vigil, ends: &[String], records: &[Record]) -> String {
    let Environment { version, channel, platform, os_release, arch, cpus, memory_mb, free_memory_mb, .. } =
        &summary.environment;
    let Environment { pid, started_at, trace, providers, settings, .. } = &summary.environment;
    let count = |(level, name)| format!("{} {name}", summary.counts.get(&level).copied().unwrap_or_default());
    let levels = [(Level::Error, "errors"), (Level::Warn, "warnings"), (Level::Info, "info"), (Level::Debug, "debug")];
    let counts = levels.map(count).join(", ");
    let mut lines = vec![
        "Boite diagnostics".into(),
        format!("Generated {} (times are UTC).", summary.generated_at.precise()),
        format!("Window: since {}, {} records: {counts}.", summary.since.precise(), records.len()),
        "Anonymized: paths, names, addresses and private hosts are placeholders. The ids are real.".into(),
        "\n## Environment".into(),
        format!("Boite {version} ({channel}), process {pid}, started {}, processes by {trace}", started_at.precise()),
        format!("{platform} {os_release} {arch}, {cpus} processors, {free_memory_mb} of {memory_mb} MB free"),
        vigil.to_string(),
        "\n## Agents".into(),
    ];
    lines.extend(providers.iter().map(ToString::to_string));
    lines.push(format!("\n## Settings\n{}", Value::Object(settings.clone())));
    lines.push(format!("\n## Problems ({} kinds)", summary.problems.len()));
    lines.extend(summary.problems.iter().map(|trouble| trouble.to_string()));
    lines.push(format!("\n## Threads ({})", summary.threads.len()));
    lines.extend(summary.threads.iter().map(|it| it.to_string()));
    lines.push("\n## Log files".into());
    lines.extend(summary.log_files.iter().map(|file| format!("{} {} bytes", file.name, file.bytes)));
    lines.extend(ends.iter().cloned());
    lines.push(format!("\n## Timeline ({} records, oldest first)", records.len()));
    lines.extend(records.iter().rev().map(ToString::to_string));
    lines.join("\n") + "\n"
}

async fn report(ctx: Ctx, asked: ReportParams) -> Result<Reported> {
    // How many each client sent in the minute that runs.
    static SAID: Mutex<(i64, BTreeMap<ClientId, usize>)> = Mutex::new((0, BTreeMap::new()));
    if !(1..=50).contains(&asked.records.len()) {
        return Err(Error::Invalid("records: expected 1 to 50 of them".into()));
    }
    let now = Time::now();
    let (accepted, is_first) = {
        let (minute, counts) = &mut *SAID.lock();
        if replace(minute, now.0 / 60_000) != now.0 / 60_000 {
            counts.clear();
        }
        let count = counts.entry(ctx.client).or_default();
        let accepted = asked.records.len().min(A_MINUTE.saturating_sub(*count));
        let is_first = accepted < asked.records.len() && *count < A_MINUTE;
        *count += accepted;
        (accepted, is_first)
    };
    if is_first {
        let message =
            format!("A client sent more than {A_MINUTE} diagnostics in a minute; the rest of this minute is dropped");
        let data = json!({ "client": ctx.client.to_string() });
        story::told(Level::Warn, "diagnostics", "diagnostics.report-throttled", message, data);
    }
    for mut line in asked.records.into_iter().take(accepted) {
        let is_near = line.at - now < logs::LATE && now - line.at < logs::LATE;
        line.at = if is_near { line.at } else { now };
        // One this core does not know, or one a guest did not open, says nothing.
        line.thread_id = line.thread_id.filter(|thread| {
            let is_open = || ctx.app.hub.lock().watches(ctx.client, Audience::Watchers(*thread));
            let is_known = || ctx.app.read(|view| view.find::<Thread>(*thread)).is_ok_and(|thread| thread.is_some());
            (!ctx.caller.is_guest() || is_open()) && is_known()
        });
        line.turn_id = None;
        (line.source, line.event) = (clean(&line.source, 60), clean(&line.event, 100));
        line.data.get_or_insert_default().insert("guest".into(), ctx.caller.is_guest().into());
        logs::keep(Origin::Ui, line, false);
    }
    Ok(Reported { accepted })
}
