//! What the lines of a time come to: how many there are, the problems, the conversations they are about, and the machine.

use super::{causes, reach};
use crate::{
    App, error::Result, logs, order, router::Ctx, settings::settings, store::View, threads, veil::Veil, words,
};
use api::{
    ThreadId, Time,
    logs::{Data, Environment, Installed, Level, Mentioned, Record, Summary, SummaryParams, Trouble},
    policy::Fault,
    projects::Project,
    settings::Settings,
    threads::Thread,
};
use host::{machine, task::spawn_blocking};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    env::consts::OS,
    path::Path,
    process,
    sync::Arc,
    thread::available_parallelism,
    time::Duration,
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How an agent stands that a conversation can start with.
pub const AVAILABLE: &str = "available";

/// The lines of a time as anybody may read them, the newest first, and what they come to.
pub struct Told {
    pub records: Vec<Record>,
    pub summary: Summary,
    /// What hid the rest.
    pub veil: Veil,
}

impl Told {
    pub async fn of(ctx: Ctx, asked: SummaryParams, focus: Option<ThreadId>, limit: usize) -> Result<Self> {
        let app = ctx.app;
        let since = asked.since.unwrap_or_else(|| Time::now() - DAY);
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
            Ok(Self { records, summary, veil })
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
    let threads = "WHERE rowid IN (SELECT rowid FROM threads INDEXED BY threads_shown
                          WHERE NOT archived AND updated >= ?1
                          UNION SELECT rowid FROM threads WHERE id IN (SELECT value FROM json_each(?2)))";
    let threads = view.rows::<Thread>(threads, (since, serde_json::to_string(&named)?))?.into_iter();
    let threads = threads.filter(|thread| family.is_none_or(|family| family.contains(&thread.id)));
    let mut wrong = HashMap::<_, Vec<_>>::new();
    for Record { line, .. } in records.iter().filter(|record| record.line.level >= Level::Warn) {
        wrong.entry((line.thread_id, line.level)).or_default().push(line);
    }
    let mentioned = threads.map(|thread| {
        let of = |level| wrong.get(&(Some(thread.id), level)).map_or(&[][..], Vec::as_slice);
        Mentioned {
            thread_id: thread.id,
            project: veil.project(thread.project_id.and_then(|id| paths.get(&id)).map(String::as_str)),
            warnings: of(Level::Warn).len(),
            errors: of(Level::Error).len(),
            last_error: of(Level::Error).first().map(|line| words::start(&line.message, 300)),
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
        turn_problems: causes::of(records),
        threads: mentioned.collect(),
        log_files: logs::files(app),
        counts,
        since,
    })
}

/// What went wrong, once for each place it did.
fn troubles(records: &[Record]) -> Vec<Trouble> {
    let mut troubles: HashMap<_, Trouble> = HashMap::new();
    for Record { origin, line, .. } in records.iter().filter(|record| record.line.level >= Level::Warn) {
        let trouble = troubles.entry((*origin, &line.source, &line.event, line.level)).or_insert_with(|| Trouble {
            origin: *origin,
            source: line.source.clone(),
            event: line.event.clone(),
            level: line.level,
            count: 0,
            first_at: line.at,
            last_at: line.at,
            message: words::start(&line.message, 500),
            thread_ids: vec![],
            // Whose account it is about.
            provider_id: line.data.as_ref().and_then(|data| data.get("providerId")?.as_str()).map(String::from),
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
    order::by_key(&mut troubles, |trouble| Reverse((trouble.level, trouble.last_at)));
    troubles
}

fn environment(app: &App, view: &View, veil: &Veil) -> Result<Environment> {
    let memory = machine::memory();
    let started_at = logs::started();
    Ok(Environment {
        version: crate::update::VERSION.clone(),
        channel: app.channel.clone(),
        bundle_hash: None,
        platform: OS.into(),
        os_release: machine::label().unwrap_or_default(),
        os_version: None,
        arch: crate::update::PROCESSOR.into(),
        cpus: available_parallelism().map_or(1, usize::from),
        memory_mb: memory.map_or(0, |memory| memory.total >> 20),
        free_memory_mb: memory.and_then(|memory| memory.available).unwrap_or(0) >> 20,
        runtime: "rust".into(),
        pid: process::id(),
        started_at,
        uptime_ms: (Time::now() - started_at).as_millis() as u64,
        trace: format!("{} {}", host::OS, host::FOLLOWS.0),
        providers: installed(app, veil),
        settings: chosen(&settings(view)?)?,
    })
}

/// The settings that are a number or a switch, and of some others as much as names nothing of the person.
fn chosen(settings: &Settings) -> Result<Data> {
    let Value::Object(all) = api::to_value(settings)? else { unreachable!("settings are an object") };
    let mut chosen: Data = all.into_iter().filter(|(_, value)| value.is_boolean() || value.is_number()).collect();
    let proxy = settings.subscription_proxy.as_ref().is_some_and(|proxy| proxy.enabled);
    if let Some(by) = &settings.title_model {
        chosen.insert("titleModel".into(), format!("{}/{}", by.provider_id.0, by.model.0).into());
    }
    chosen.insert("publicUrl".into(), if settings.public_url.is_some() { "set" } else { "unset" }.into());
    chosen.insert("subscriptionProxy".into(), if proxy { "on" } else { "off" }.into());
    Ok(chosen)
}

/// Every agent, and what each file that describes none has wrong.
fn installed(app: &App, veil: &Veil) -> Vec<Installed> {
    let all = app.providers.all();
    let known = all.iter().map(|provider| {
        let state = provider.runnable().map_or_else(|why| veil.text(&why.problem().message), |_| AVAILABLE.into());
        Installed { id: provider.id.clone(), version: provider.version().map(String::from), state }
    });
    let rejected = app.providers.rejected().into_iter().map(|Fault { file, field, message, .. }| {
        let name = Path::new(&file).file_name().unwrap_or_default().to_string_lossy();
        let state = words::start(&veil.text(&format!("rejected: {field}: {message}")), 200);
        Installed { id: veil.text(&name), version: None, state }
    });
    known.chain(rejected).collect()
}
