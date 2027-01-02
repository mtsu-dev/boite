//! What agents cost. The host measures, and only when somebody asks or watches an agent work.

mod machine;
mod own;
pub mod whole;

pub use own::give_back;

use crate::{
    App,
    accounts::logins,
    error::{Result, log},
    memory::{self, Guard},
    order, processes,
    router::{Ctx, Routes},
    settings::settings,
    terminals,
    turns::{self, Run},
};
use api::{
    Audience, ThreadId, Time,
    accounts::Account,
    resources::{
        AgentUsage, Bytes, KillTree, KillTreeAnswer, Known, List, Machine, Memory, MemoryStatus, ProcessRecord,
        Snapshot, ThreadResources, Usage, UsageParams,
    },
    threads::{Load, LoadChanged, Thread, ThreadStatus},
    turns::StopParams,
};
use host::{ChildId, METERS, Measure, Process, Traffic};
use parking_lot::Mutex;
use std::{
    cmp::Reverse,
    collections::HashMap,
    mem::replace,
    time::{Duration, Instant},
};
use tokio::time::sleep;

/// How often the agents at work are looked at while somebody is there to see it.
const PACE: Duration = Duration::from_secs(1);
/// And while nobody is: often enough for the memory, which they can fill all the same.
const UNSEEN: Duration = Duration::from_secs(5);
/// How long what is read and written is counted after somebody asked for it.
const WATCHED: Duration = Duration::from_secs(6);
const NO_DISK: &str = "No current per-agent storage sample";
const NO_NETWORK: &str = "No current per-agent network sample";
const DISK: &str =
    "Observed task storage reads and page-dirtying writes; short-lived tasks and final exits may be missed";
const NETWORK: &str = "Observed TCP payload, including loopback, on uniquely owned sockets; UDP, short connections and \
                       protocol overhead are excluded";
/// What is measured is known. An agent of which nothing is, is not listed.
const KNOWN: Known = Known { cpu: true, memory: true };

/// What is counted while somebody watches.
#[derive(Default)]
pub struct Watched {
    machine: machine::Reading,
    until: Mutex<Option<Instant>>,
}

impl Watched {
    /// Whether what is read and written is counted now, for whoever asks or for another client.
    fn counts(&self, asked: bool) -> bool {
        let (mut until, now) = (self.until.lock(), Instant::now());
        if asked {
            *until = Some(now + WATCHED);
        }
        until.is_some_and(|until| now < until)
    }
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, _| list(ctx.app));
    routes.call::<Usage, _>(|ctx, asked| usage(ctx, asked));
    routes.call::<Machine, _>(|ctx, _| machine::snapshot(ctx.app));
    routes.call::<Memory, _>(|ctx, _| memory(ctx.app));
    routes.call::<KillTree, _>(|Ctx { app, .. }, asked| async move {
        let Some(run) = app.read(|view| view.find::<Run>(asked.thread_id))? else {
            return Ok(KillTreeAnswer { killed: 0 });
        };
        let (agent, runs) = (run.child, [run]);
        let measures = whole::measure(app, &runs, vec![]).await;
        let servers = whole::servers(app, &runs);
        // Its work ends as with Stop. An agent that is only killed is started again a minute later.
        let stop = StopParams { thread_id: asked.thread_id, expected_turn_id: None };
        app.write(|tx| turns::stop_one(tx, stop))?;
        // One that is only starting is not measured yet.
        servers.into_keys().chain([agent]).for_each(|child| app.host.kill(child, Duration::ZERO));
        let killed = measures.iter().find(|measure| measure.child == agent).map_or(1, |it| it.load.processes);
        Ok(KillTreeAnswer { killed })
    });
}

/// An agent, and what it uses.
struct Agent {
    /// None while it signs an account in, which it does outside of any conversation.
    thread: Option<Thread>,
    provider: String,
    program: String,
    measure: Measure,
}

impl Agent {
    fn load(&self) -> Load {
        shown(self.measure.load)
    }
}

/// Every agent there is with its processes, the busiest first.
async fn everything(app: &'static App) -> Result<Vec<Agent>> {
    let runs = app.read(|view| view.rows::<Run>("", []))?;
    agents(app, whole::measure(app, &runs, runs.iter().map(|run| run.child).collect()).await)
}

/// The agents that were measured, the busiest first.
fn agents(app: &'static App, measures: Vec<Measure>) -> Result<Vec<Agent>> {
    let mut measures: HashMap<_, _> = measures.into_iter().map(|measure| (measure.child, measure)).collect();
    let mut agents = app.read(|view| {
        let mut agents = vec![];
        for run in view.rows::<Run>("", [])? {
            if let Some(measure) = measures.remove(&run.child) {
                let thread: Thread = view.get(run.thread)?;
                let (provider, program) = (thread.provider_id.clone(), run.session.program);
                agents.push(Agent { thread: Some(thread), provider, program, measure });
            }
        }
        for (child, account) in logins::signing_in(view).into_iter().chain(terminals::signing_in(view)?) {
            if let Some((measure, account)) = measures.remove(&child).zip(view.find::<Account>(account)?) {
                agents.push(Agent { thread: None, provider: account.provider_id, program: String::new(), measure });
            }
        }
        Ok(agents)
    })?;
    order::by(&mut agents, |a, b| b.measure.load.cpu_percent.total_cmp(&a.measure.load.cpu_percent));
    Ok(agents)
}

/// Looks at the agents for as long as one of them works: what they use for the clients, what they start for whoever
/// watches, and whether it is more than the person allows.
pub fn start(app: &'static App) {
    host::task::spawn(async move {
        let (mut guard, mut followed) = (Guard::default(), vec![]);
        loop {
            let (stirred, seen, works) = {
                let hub = app.hub.lock();
                (hub.stirred.clone(), hub.has_clients(), hub.live().threads().next().is_some())
            };
            // Once more after the last turn, for what ended with it, and until the memory is said to be enough again.
            if !works && followed.is_empty() && !guard.is_critical() {
                app.wake.wanted.send_replace(false);
                stirred.notified().await;
                continue;
            }
            if let Err(error) = look(app, &mut guard, &mut followed).await {
                log!("what the agents use is not known: {error:?}");
                followed.clear();
            }
            sleep(if seen { PACE } else { UNSEEN }).await;
        }
    });
}

async fn look(app: &'static App, guard: &mut Guard, followed: &mut Vec<ChildId>) -> Result<()> {
    let (runs, settings, works) = app.read(|view| {
        // One that waits for a person does not work.
        let works = "SELECT 1 FROM turns JOIN threads ON threads.id = turns.thread
                      WHERE (turns.status = 'queued' OR turns.status = 'running')
                        AND threads.data ->> 'status' IN ('queued', 'running') LIMIT 1";
        Ok((view.rows::<Run>("", [])?, settings(view)?, view.one::<i64>(works, [])?.is_some()))
    })?;
    app.wake.wanted.send_replace(settings.keep_awake && works);
    // What the system tells of an agent is gone with it, and somebody may only look at the conversation afterwards.
    let is_told = host::FOLLOWS.0 == "events";
    let watched: Vec<_> = {
        let hub = app.hub.lock();
        let is_watched = |run: &&Run| run.turn.is_some() && (is_told || hub.is_watched(Audience::Watchers(run.thread)));
        runs.iter().filter(is_watched).map(|run| run.child).collect()
    };
    let before = replace(followed, watched.clone());
    let inside = before.into_iter().filter(|child| !watched.contains(child)).chain(watched.iter().copied()).collect();
    let measures = whole::measure(app, &runs, inside).await;
    for measure in measures.iter().filter(|measure| !measure.inside.is_empty()) {
        let Some(run) = runs.iter().find(|run| run.child == measure.child) else { continue };
        // On a full disk nothing is written down, and the memory is still looked after.
        if let Err(error) = processes::follow(app, run.thread, measure) {
            log!("{}: what its agent started is not written down: {error:?}", run.thread);
        }
    }
    guard.check(app, &settings, &runs, &measures).await?;
    tell(app, &runs, &measures);
    Ok(())
}

/// Passes on what each agent at work uses, where a person would see the difference.
fn tell(app: &'static App, runs: &[Run], measures: &[Measure]) {
    let mut hub = app.hub.lock();
    for Measure { child, load, .. } in measures {
        let Some(run) = runs.iter().find(|run| run.child == *child) else { continue };
        let (thread, load) = (run.thread, shown(*load));
        // A turn that ended meanwhile has nothing live left, and this must not bring it back.
        let Some(running) = hub.live().get(thread) else { continue };
        if running.load.is_none_or(|before| is_news(before, load)) {
            hub.live_mut().edit(thread).load = Some(load);
            hub.emit(&LoadChanged { thread_id: thread, load });
        }
    }
}

fn shown(load: host::Load) -> Load {
    let memory_bytes = load.resident.unwrap_or(load.memory);
    Load { processes: load.processes, cpu_percent: load.cpu_percent, memory_bytes }
}

fn is_news(before: Load, now: Load) -> bool {
    before.processes != now.processes
        || (before.cpu_percent - now.cpu_percent).abs() > 1.0
        || before.memory_bytes.abs_diff(now.memory_bytes) > 1 << 20
}

pub async fn list(app: &'static App) -> Result<Vec<ThreadResources>> {
    let row = |agent: Agent| {
        let (load, thread) = (agent.load(), agent.thread?);
        Some(ThreadResources {
            thread_id: thread.id,
            title: thread.title,
            status: thread.status,
            live: live(app, thread.id, agent.program, &agent.measure),
            load,
            load_available: KNOWN,
        })
    };
    Ok(everything(app).await?.into_iter().filter_map(row).collect())
}

/// The processes of an agent, the last that started first. Of one whose system says nothing, itself.
fn live(app: &App, thread: ThreadId, program: String, agent: &Measure) -> Vec<ProcessRecord> {
    let itself = [Process { pid: agent.pid, since: agent.since, program, ..Process::default() }];
    let known = if agent.inside.is_empty() { &itself } else { &agent.inside[..] };
    let runs = known.iter().filter(|process| process.ended.is_none());
    let mut live: Vec<_> = runs.map(|process| processes::record(&app.secrets.known, thread, process)).collect();
    order::by_key(&mut live, |record| Reverse(record.started_at));
    live
}

async fn usage(Ctx { app, caller, .. }: Ctx, UsageParams { watch }: UsageParams) -> Result<Snapshot> {
    let runs = app.read(|view| view.rows::<Run>("", []))?;
    let is_watched = app.watched.counts(watch);
    let measures = if is_watched { whole::watch(app, &runs).await } else { whole::measure(app, &runs, vec![]).await };
    let mut sign_ins = HashMap::new();
    let row = |agent: Agent| {
        let (load, Measure { disk, network, .. }) = (agent.load(), agent.measure);
        let usage = AgentUsage {
            thread_id: String::new(),
            title: "Sign-in".into(),
            provider_id: agent.provider,
            model: None,
            status: ThreadStatus::Running,
            project_id: None,
            parent_thread_id: None,
            load,
            load_available: KNOWN,
            disk: disk.map_or_else(|| Bytes::unknown(NO_DISK), |seen| bytes(seen, METERS[0], DISK)),
            network: network.map_or_else(|| Bytes::unknown(NO_NETWORK), |seen| bytes(seen, METERS[1], NETWORK)),
        };
        let Some(thread) = agent.thread else {
            let count = sign_ins.entry(usage.provider_id.clone()).and_modify(|count| *count += 1).or_insert(1);
            let more = if *count > 1 { format!(":{count}") } else { String::new() };
            // The account stays out of it: a phone reads this too.
            return AgentUsage { thread_id: format!("login:{}{more}", usage.provider_id), ..usage };
        };
        AgentUsage {
            thread_id: thread.id.to_string(),
            title: thread.title,
            model: thread.model,
            status: thread.status,
            project_id: thread.project_id,
            parent_thread_id: thread.parent_thread_id,
            ..usage
        }
    };
    let hidden = app.hub.lock().live().hidden(caller);
    let is_shown = |agent: &Agent| agent.thread.as_ref().is_none_or(|thread| !hidden.contains(&thread.id));
    let agents = agents(app, measures)?.into_iter().filter(is_shown).map(row).collect();
    Ok(Snapshot { sampled_at: Time::now(), agents })
}

/// One that ended between two looks did more than was seen, so what is known is never all.
fn bytes(seen: Traffic, source: &str, note: &str) -> Bytes {
    Bytes {
        read_bytes: Some(seen.read),
        write_bytes: Some(seen.wrote),
        read_bytes_per_second: seen.pace.map(|[read, _]| read),
        write_bytes_per_second: seen.pace.map(|[_, wrote]| wrote),
        sampled_at: Some(Time::now()),
        since: Some(Time(seen.since.cast_signed())),
        coverage: "partial".into(),
        source: source.into(),
        note: note.into(),
    }
}

async fn memory(app: &'static App) -> Result<MemoryStatus> {
    let runs = app.read(|view| view.rows::<Run>("", []))?;
    let agents = agents(app, whole::measure(app, &runs, vec![]).await)?;
    let used = agents.iter().filter(|agent| agent.thread.is_some()).map(|agent| agent.measure.load.memory);
    let (limits, available_bytes) = memory::now(&app.read(|view| settings(view))?);
    let state = memory::state(&limits, used.clone(), available_bytes);
    Ok(MemoryStatus { state, agent_bytes: used.sum(), available_bytes, limits })
}
