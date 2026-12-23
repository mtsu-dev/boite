//! What agents cost. The host measures, and only when somebody asks or watches an agent work.

mod bytes;
mod machine;

use crate::{
    App,
    accounts::logins,
    error::{Result, log},
    memory::{self, Guard},
    processes,
    router::{Ctx, Routes},
    settings::settings,
    terminals,
    turns::Run,
};
use api::{
    Audience, ThreadId, Time,
    accounts::Account,
    resources::{
        AgentUsage, Bytes, KillTree, KillTreeAnswer, Known, List, Machine, Memory, MemoryStatus, ProcessRecord,
        Snapshot, ThreadResources, Usage, UsageParams,
    },
    threads::{Load, LoadChanged, Thread, ThreadStatus},
};
use host::{ChildId, Measure, Process, machine::moved};
use std::{
    cmp::Reverse,
    collections::HashMap,
    mem::replace,
    time::{Duration, Instant},
};
use tokio::{task::spawn_blocking, time::sleep};

/// How often the agents at work are looked at while somebody is there to see it.
const PACE: Duration = Duration::from_secs(1);
/// And while nobody is: often enough for the memory, which they can fill all the same.
const UNSEEN: Duration = Duration::from_secs(5);
/// What is measured is known. An agent of which nothing is, is not listed.
const KNOWN: Known = Known { cpu: true, memory: true };

/// What is counted while somebody watches.
#[derive(Default)]
pub struct Watched {
    machine: machine::Reading,
    bytes: bytes::Counted,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, _| list(ctx.app));
    routes.call::<Usage, _>(|ctx, asked| usage(ctx.app, asked));
    routes.call::<Machine, _>(|ctx, _| machine::snapshot(ctx.app));
    routes.call::<Memory, _>(|ctx, _| memory(ctx.app));
    routes.call::<KillTree, _>(|Ctx { app, .. }, asked| async move {
        let is_asked = |agent: &Agent| agent.thread.as_ref().is_some_and(|thread| thread.id == asked.thread_id);
        let agent = agents(app, false).await?.into_iter().find(is_asked);
        // The turn it works on ends with it, as when an agent ends by itself.
        agent.as_ref().inspect(|agent| app.host.kill(agent.measure.child, Duration::ZERO));
        // One that just started was not counted yet, and is there all the same.
        Ok(KillTreeAnswer { killed: agent.map_or(0, |agent| agent.measure.load.processes.max(1)) })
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

/// Every agent there is, the busiest first, with the processes `inside` of it or without.
async fn agents(app: &'static App, inside: bool) -> Result<Vec<Agent>> {
    let inside = if inside { app.read(|view| view.rows::<Run>("", []))? } else { vec![] };
    let looks = app.host.measure(inside.into_iter().map(|run| run.child).collect()).await;
    let mut measures: HashMap<_, _> = looks.into_iter().map(|measure| (measure.child, measure)).collect();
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
    agents.sort_by(|a, b| b.measure.load.cpu_percent.total_cmp(&a.measure.load.cpu_percent));
    Ok(agents)
}

/// Looks at the agents for as long as one of them works: what they use for the clients, what they start for whoever
/// watches, and whether it is more than the person allows.
pub fn start(app: &'static App) {
    tokio::spawn(async move {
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
    let watched: Vec<_> = {
        let hub = app.hub.lock();
        let is_watched = |run: &&Run| run.turn.is_some() && hub.is_watched(Audience::Watchers(run.thread));
        runs.iter().filter(is_watched).map(|run| run.child).collect()
    };
    let before = replace(followed, watched.clone());
    let inside = before.into_iter().filter(|child| !watched.contains(child)).chain(watched.iter().copied()).collect();
    let measures = app.host.measure(inside).await;
    for measure in measures.iter().filter(|measure| !measure.inside.is_empty()) {
        if let Some(run) = runs.iter().find(|run| run.child == measure.child) {
            processes::follow(app, run.thread, measure)?;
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
    Load { processes: load.processes, cpu_percent: load.cpu_percent, memory_bytes: load.memory }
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
    Ok(agents(app, true).await?.into_iter().filter_map(row).collect())
}

/// The processes of an agent, the last that started first. Of one whose system says nothing, itself.
fn live(app: &App, thread: ThreadId, program: String, agent: &Measure) -> Vec<ProcessRecord> {
    let itself = [Process { pid: agent.pid, since: agent.since, program, ..Process::default() }];
    let known = if agent.inside.is_empty() { &itself } else { &agent.inside[..] };
    let runs = known.iter().filter(|process| process.ended.is_none());
    let mut live: Vec<_> = runs.map(|process| processes::record(&app.secrets.known, thread, process)).collect();
    live.sort_by_key(|record| Reverse(record.started_at));
    live
}

async fn usage(app: &'static App, UsageParams { watch }: UsageParams) -> Result<Snapshot> {
    let agents = agents(app, watch).await?;
    let bytes = &app.watched.bytes;
    if watch {
        let now = Instant::now();
        let runs =
            |agent: &Agent| agent.measure.inside.iter().filter(|it| it.ended.is_none()).map(|it| it.pid).collect();
        let looks: Vec<(ChildId, Vec<u32>)> = agents.iter().map(|agent| (agent.measure.child, runs(agent))).collect();
        // It opens some files for each thread there is.
        let look = move || looks.iter().for_each(|(child, inside)| bytes.look(*child, now, || moved(inside)));
        spawn_blocking(look).await?;
    }
    let mut sign_ins = HashMap::new();
    let row = |agent: Agent| {
        let (load, disk) = (agent.load(), bytes.last(agent.measure.child));
        let network = Bytes::unknown("No current per-agent network sample");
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
            disk,
            network,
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
    Ok(Snapshot { sampled_at: Time::now(), agents: agents.into_iter().map(row).collect() })
}

async fn memory(app: &'static App) -> Result<MemoryStatus> {
    let agents = agents(app, false).await?;
    let used = agents.iter().filter(|agent| agent.thread.is_some()).map(|agent| agent.measure.load.memory);
    let (limits, available_bytes) = memory::now(&app.read(|view| settings(view))?);
    let state = memory::state(&limits, used.clone(), available_bytes);
    Ok(MemoryStatus { state, agent_bytes: used.sum(), available_bytes, limits })
}
