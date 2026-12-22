//! What Boite makes of its [log](crate::logs) when something went wrong: what the problems are, a file a developer can
//! solve them from, and the issue it goes with. All of it passes through the [`Veil`] first.

use crate::{
    App, Caller,
    error::{Error, Result, log, refuse},
    logs,
    providers::Provider,
    router::{Ctx, Routes},
    settings::settings,
    store::View,
    threads, tickets,
    veil::{Veil, clean},
};
use api::{
    Empty, ThreadId, Time,
    logs::{
        Data, Drafted, Environment, Export, ExportFile, ExportParams, Exported, ExportedFile, Installed, Issue,
        IssueParams, Level, Login, Logs, LogsParams, Mentioned, Origin, Query, Read, Record, Report, ReportParams,
        Reported, Scope, Summarize, Summary, SummaryParams, Trouble,
    },
    projects::Project,
    threads::Thread,
    trace::Vigil,
};
use host::machine;
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    env::consts::{ARCH, OS},
    fs, process,
    sync::Arc,
    thread::available_parallelism,
    time::Duration,
};
use tokio::{process::Command, task::spawn_blocking};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How many lines an export has.
const MOST: usize = 20_000;
/// How many exports stay in the folder of the log.
const KEPT: usize = 10;
/// How many lines all clients together may send in a minute: what they say must not push out what the core says.
const A_MINUTE: usize = 300;
const REPOSITORY: &str = "mtsu-dev/boite";
/// What GitHub takes in an issue, and what fits in the address of a new one.
const BODY: usize = 60_000;
const ADDRESS: usize = 2000;

pub fn routes(routes: &mut Routes) {
    routes.call::<Read, _>(read);
    routes.call::<Logs, _>(lines);
    routes.call::<Summarize, _>(|ctx, asked| async move { Ok(Told::of(ctx, asked, None, MOST).await?.summary) });
    routes.call::<Export, _>(export);
    routes.call::<ExportFile, _>(|ctx, _: Empty| async move {
        let Exported { name, bytes, path, .. } = export(ctx, ExportParams::default()).await?;
        let Some(path) = path else { refuse!("The report could not be saved on this machine.") };
        Ok(ExportedFile { name, bytes, url: tickets::open(ctx.app, path.into(), "text/plain; charset=utf-8") })
    });
    routes.call::<Issue, _>(issue);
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

/// The lines of a time as anybody may read them, the newest first, and what they come to.
struct Told {
    records: Vec<Record>,
    summary: Summary,
}

impl Told {
    async fn of(ctx: Ctx, asked: SummaryParams, focus: Option<ThreadId>, limit: usize) -> Result<Self> {
        let app = ctx.app;
        let since = asked.since.unwrap_or(Time(Time::now().0 - DAY.as_millis() as i64));
        let (veil, family) = app.read(|view| {
            let family = reach(view, ctx.caller, asked.thread_id)?;
            let focus = focus.filter(|_| family.is_none()).map(|thread| threads::family(view, thread)).transpose()?;
            Ok((Veil::new(app, view)?, family.or(focus.map(|focus| focus.into_iter().collect()))))
        })?;
        let near = family.clone();
        let is_near = move |record: &Record| {
            near.as_ref().zip(record.line.thread_id).is_none_or(|(family, thread)| family.contains(&thread))
        };
        let found = logs::read(since, limit, is_near).await;
        spawn_blocking(move || {
            let records: Vec<_> = found.into_iter().map(|record| veil.record(Arc::unwrap_or_clone(record))).collect();
            let summary = app.read(|view| summary(app, view, &records, since, &veil, family.as_ref()))?;
            Ok(Self { records, summary })
        })
        .await?
    }
}

fn summary(
    app: &App,
    view: &View,
    records: &[Record],
    since: Time,
    veil: &Veil,
    family: Option<&HashSet<ThreadId>>,
) -> Result<Summary> {
    let mut counts = BTreeMap::from([Level::Debug, Level::Info, Level::Warn, Level::Error].map(|level| (level, 0)));
    records.iter().for_each(|record| *counts.entry(record.line.level).or_default() += 1);
    let paths: HashMap<_, _> = view.rows::<Project>("", [])?.into_iter().map(|it| (it.id, it.path)).collect();
    let named: HashSet<_> =
        records.iter().flat_map(|record| [record.line.thread_id, record.parent_thread_id]).flatten().collect();
    let threads = view.rows::<Thread>("", [])?.into_iter().filter(|thread| {
        let moved = !thread.archived && thread.updated_at >= since;
        family.is_none_or(|family| family.contains(&thread.id)) && (moved || named.contains(&thread.id))
    });
    let mentioned = threads.map(|thread| {
        let of = |level| {
            let is_it = move |record: &&Record| record.line.thread_id == Some(thread.id) && record.line.level == level;
            records.iter().filter(is_it)
        };
        Mentioned {
            thread_id: thread.id,
            project: veil.project(thread.project_id.and_then(|id| paths.get(&id)).map(String::as_str)),
            warnings: of(Level::Warn).count(),
            errors: of(Level::Error).count(),
            last_error: of(Level::Error).next().map(|record| record.line.message.chars().take(300).collect()),
            provider_id: thread.provider_id.clone(),
            model: thread.model.clone(),
            effort: thread.effort.clone(),
            status: thread.status,
            parent_thread_id: thread.parent_thread_id,
            archived: thread.archived,
            created_at: thread.created_at,
            updated_at: thread.updated_at,
        }
    });
    Ok(Summary {
        generated_at: Time::now(),
        environment: environment(app, view, veil)?,
        problems: troubles(records),
        threads: mentioned.collect(),
        log_files: logs::files(app),
        counts,
        since,
    })
}

/// What went wrong, once for each place it did.
fn troubles(records: &[Record]) -> Vec<Trouble> {
    let mut troubles: HashMap<_, Trouble> = HashMap::new();
    for Record { origin, line, provider_id, .. } in records.iter().filter(|record| record.line.level >= Level::Warn) {
        let trouble = troubles.entry((*origin, &line.source, &line.event, line.level)).or_insert_with(|| Trouble {
            origin: *origin,
            source: line.source.clone(),
            event: line.event.clone(),
            level: line.level,
            count: 0,
            first_at: line.at,
            last_at: line.at,
            message: line.message.chars().take(500).collect(),
            thread_ids: vec![],
            provider_id: provider_id.clone(),
        });
        trouble.count += 1;
        trouble.first_at = line.at;
        if let Some(thread) = line.thread_id.filter(|thread| !trouble.thread_ids.contains(thread))
            && trouble.thread_ids.len() < 5
        {
            trouble.thread_ids.push(thread);
        }
    }
    let mut troubles: Vec<_> = troubles.into_values().collect();
    troubles.sort_by_key(|trouble| Reverse((trouble.level, trouble.last_at)));
    troubles
}

fn environment(app: &App, view: &View, veil: &Veil) -> Result<Environment> {
    let Value::Object(settings) = serde_json::to_value(settings(view)?)? else {
        unreachable!("settings are an object")
    };
    let memory = machine::memory();
    let started_at = logs::started();
    Ok(Environment {
        version: crate::update::VERSION.clone(),
        channel: app.channel.clone(),
        bundle_hash: None,
        platform: OS.into(),
        os_release: machine::label().unwrap_or_default(),
        os_version: None,
        arch: ARCH.into(),
        cpus: available_parallelism().map_or(1, usize::from),
        memory_mb: memory.map_or(0, |memory| memory.total >> 20),
        free_memory_mb: memory.and_then(|memory| memory.available).unwrap_or(0) >> 20,
        runtime: "rust".into(),
        pid: process::id(),
        started_at,
        uptime_ms: (Time::now() - started_at).as_millis() as u64,
        trace: format!("{OS} {}", host::FOLLOWS.0),
        providers: app.providers.all().iter().map(|provider| installed(provider, veil)).collect(),
        settings: settings.into_iter().filter(|(_, value)| value.is_boolean() || value.is_number()).collect::<Data>(),
    })
}

fn installed(provider: &Provider, veil: &Veil) -> Installed {
    let state = provider.runnable().map_or_else(|why| veil.text(&why.problem().message), |_| "available".into());
    Installed { id: provider.id.clone(), version: provider.version().map(String::from), state }
}

async fn export(ctx: Ctx, asked: ExportParams) -> Result<Exported> {
    let limit = between(asked.limit, MOST, MOST)?;
    let span = SummaryParams { thread_id: asked.thread_id, since: asked.since };
    let Told { records, summary } = Told::of(ctx, span, asked.focus_thread_id, limit).await?;
    let app = ctx.app;
    let is_agent = matches!(ctx.caller, Caller::Agent(_));
    let exported = spawn_blocking(move || {
        let text = report_of(&summary, app.wake.vigil(), &records);
        let stamp = Time::now().precise().replace(['-', ':', '.', 'Z'], "").replace(' ', "-");
        let name = format!("boite-diagnostics-{stamp}.txt");
        let path = logs::folder(app).join("exports").join(&name);
        let saved = crate::disk::write_whole(&path, &text).and_then(|()| forget_old(app));
        if let Err(error) = &saved {
            log!("the report could not be saved: {error}");
        }
        let path = saved.is_ok().then(|| path.to_string_lossy().into_owned()).filter(|_| !is_agent);
        Exported { name, path, bytes: text.len(), records: records.len(), text, summary }
    });
    Ok(exported.await?)
}

fn forget_old(app: &App) -> std::io::Result<()> {
    let files = fs::read_dir(logs::folder(app).join("exports"))?;
    // Their names begin with their time.
    let mut files: Vec<_> = files.filter_map(|file| Some(file.ok()?.path())).collect();
    files.sort();
    files.iter().rev().skip(KEPT).try_for_each(fs::remove_file)
}

/// The file a developer reads.
fn report_of(summary: &Summary, vigil: Vigil, records: &[Record]) -> String {
    let Environment { version, channel, platform, os_release, arch, cpus, memory_mb, free_memory_mb, .. } =
        &summary.environment;
    let Environment { pid, started_at, trace, providers, settings, .. } = &summary.environment;
    let mut lines = vec![
        "Boite diagnostics".into(),
        format!("Made {}, of what happened since {}.", summary.generated_at.precise(), summary.since.precise()),
        "Paths, names, addresses and hosts are placeholders. The ids are real.".into(),
        "\n## Machine".into(),
        format!("Boite {version} ({channel}), process {pid}, started {}, processes by {trace}", started_at.precise()),
        format!("{platform} {os_release} {arch}, {cpus} processors, {free_memory_mb} of {memory_mb} MB free"),
        vigil.to_string(),
        "\n## Agents".into(),
    ];
    lines.extend(providers.iter().map(ToString::to_string));
    lines.push(format!("\n## Settings\n{}", Value::Object(settings.clone())));
    lines.push(format!("\n## Problems ({} kinds)", summary.problems.len()));
    lines.extend(summary.problems.iter().map(|trouble| trouble.to_string()));
    lines.push(format!("\n## Conversations ({})", summary.threads.len()));
    lines.extend(summary.threads.iter().map(|it| it.to_string()));
    lines.push(format!("\n## Log ({} lines, the oldest first)", records.len()));
    lines.extend(records.iter().rev().map(ToString::to_string));
    lines.join("\n") + "\n"
}

async fn issue(ctx: Ctx, asked: IssueParams) -> Result<Drafted> {
    let (title, description) = (asked.title.trim(), asked.description.trim());
    if !(4..=200).contains(&title.chars().count()) || title.contains(char::is_control) {
        return Err(Error::Invalid("title: expected 4 to 200 characters on one line".into()));
    }
    if !(1..=20_000).contains(&description.chars().count()) {
        return Err(Error::Invalid("description: expected 1 to 20000 characters".into()));
    }
    let veil = ctx.app.read(|view| {
        reach(view, ctx.caller, asked.thread_id)?;
        Veil::new(ctx.app, view)
    })?;
    let (title, description) = (veil.text(&clean(title, 200)), veil.text(&clean(description, 20_000)));
    let logs = ExportParams { thread_id: asked.thread_id, ..ExportParams::default() };
    let logs = if asked.include_logs == Some(false) { None } else { Some(export(ctx, logs).await?) };
    let body = body(&description, logs.as_ref(), BODY);
    let short = body_for_address(&description, logs.as_ref());
    let gh = login().await;
    let (mut url, mut error) = (None, None);
    if asked.submit == Some(true) {
        match (ctx.caller, gh) {
            // An agent that was led astray must not speak in public as its owner.
            (Caller::Agent(_), _) => {
                error = Some("An agent cannot publish an issue. Its owner opens the link and sends it.".into());
            }
            (_, Login::Ready) => match create(&title, &body).await {
                Ok(made) => url = Some(made),
                Err(why) => error = Some(clean(&format!("{why:#}"), 500)),
            },
            (_, Login::Missing) => error = Some("The GitHub CLI is not installed on this machine.".into()),
            (_, Login::Unauthenticated) => error = Some("Run `gh auth login` on this machine first.".into()),
        }
    }
    Ok(Drafted {
        repository: REPOSITORY.into(),
        prefill_url: format!(
            "https://github.com/{REPOSITORY}/issues/new?title={}&body={}",
            escaped(&title),
            escaped(&short)
        ),
        title,
        body,
        url,
        gh,
        error,
        export_path: logs.and_then(|logs| logs.path),
    })
}

/// What an issue says: the words of the person, then the machine, the problems, and as many lines as there is room for.
fn body(description: &str, logs: Option<&Exported>, most: usize) -> String {
    let mut body = format!("### What happened\n\n{description}\n");
    if let Some(Exported { text, summary, .. }) = logs {
        let Environment { version, channel, platform, os_release, arch, .. } = &summary.environment;
        body += &format!("\n### Machine\n\nBoite {version} ({channel}) on {platform} {os_release} {arch}\n");
        if !summary.problems.is_empty() {
            body += "\n### Problems\n\n";
        }
        for trouble in summary.problems.iter().take(15) {
            body += &format!("- {trouble}\n");
        }
        let log = text.rsplit("\n## Log").next().unwrap_or_default();
        let mut room = most.saturating_sub(body.len() + 40);
        let fits = |line: &&str| {
            let fits = line.len() < room;
            room = room.saturating_sub(line.len() + 1);
            fits
        };
        let mut lines: Vec<_> = log.lines().skip(1).collect::<Vec<_>>().into_iter().rev().take_while(fits).collect();
        lines.reverse();
        if !lines.is_empty() {
            body += &format!("\n### Log\n\n```text\n{}\n```\n", lines.join("\n").replace("```", "'''"));
        }
    }
    body.chars().take(most).collect()
}

/// The same, with no more than an address can hold.
fn body_for_address(description: &str, logs: Option<&Exported>) -> String {
    let lengths = std::iter::successors(Some(ADDRESS), |most| Some(most * 3 / 4));
    let bodies = lengths.map(|most| body(description, logs, most));
    bodies.into_iter().find(|body| escaped(body).len() <= ADDRESS + ADDRESS / 2).unwrap_or_default()
}

fn escaped(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
    text.bytes().map(|byte| if plain(byte) { char::from(byte).into() } else { format!("%{byte:02X}") }).collect()
}

async fn gh(args: &[&str], input: &str, limit: u64) -> anyhow::Result<process::Output> {
    let program = host::locate("gh").ok_or_else(|| anyhow::anyhow!("gh is not installed"))?;
    let mut command = Command::new(program);
    command.args(args).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    host::run(command, input.as_bytes(), Duration::from_secs(limit)).await
}

async fn login() -> Login {
    if host::locate("gh").is_none() {
        return Login::Missing;
    }
    let status = gh(&["auth", "status", "--hostname", "github.com"], "", 10).await;
    if status.is_ok_and(|said| said.status.success()) { Login::Ready } else { Login::Unauthenticated }
}

/// Where the issue is.
async fn create(title: &str, body: &str) -> anyhow::Result<String> {
    let args = ["issue", "create", "--repo", REPOSITORY, "--title", title, "--body-file", "-"];
    let said = gh(&args, body, 30).await?;
    let url = String::from_utf8_lossy(&said.stdout).trim().to_string();
    anyhow::ensure!(said.status.success() && url.starts_with("https://"), "{}", String::from_utf8_lossy(&said.stderr));
    log!(Info, "an issue was made: {url}");
    Ok(url)
}

async fn report(ctx: Ctx, asked: ReportParams) -> Result<Reported> {
    static SAID: Mutex<(i64, usize)> = Mutex::new((0, 0));
    if !(1..=50).contains(&asked.records.len()) {
        return Err(Error::Invalid("records: expected 1 to 50 of them".into()));
    }
    let now = Time::now();
    let accepted = {
        let (minute, count) = &mut *SAID.lock();
        if std::mem::replace(minute, now.0 / 60_000) != now.0 / 60_000 {
            *count = 0;
        }
        let accepted = asked.records.len().min(A_MINUTE.saturating_sub(*count));
        *count += accepted;
        accepted
    };
    for mut line in asked.records.into_iter().take(accepted) {
        let is_near = line.at - now < logs::LATE && now - line.at < logs::LATE;
        line.at = if is_near { line.at } else { now };
        // One this core does not know, or one a guest cannot see, says nothing.
        line.thread_id = line
            .thread_id
            .filter(|thread| ctx.app.read(|view| view.find::<Thread>(*thread)).is_ok_and(|thread| thread.is_some()));
        line.turn_id = None;
        (line.source, line.event) = (clean(&line.source, 60), clean(&line.event, 100));
        line.data.get_or_insert_default().insert("guest".into(), ctx.caller.is_guest().into());
        logs::keep(Origin::Ui, line);
    }
    Ok(Reported { accepted })
}
