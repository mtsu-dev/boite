//! What agents cost. The host measures, and only when somebody asks or watches an agent work.

use crate::{
    App,
    error::{Result, log},
    memory::{self, Guard},
    processes,
    router::{Ctx, Routes},
    server,
    settings::settings,
    turns::Run,
};
use api::{
    Audience, ThreadId, Time,
    resources::{
        AgentUsage, Bytes, KillTree, KillTreeAnswer, List, Machine, MachineMemory, MachineSnapshot, Memory,
        MemoryStatus, ProcessRecord, Processor, Snapshot, ThreadResources, Usage, Volume,
    },
    threads::{Load, LoadChanged, Thread},
};
use host::{ChildId, Measure, Process, machine};
use std::{
    cmp::Reverse, collections::HashMap, env::consts::OS, mem::replace, thread::available_parallelism, time::Duration,
};
use tokio::time::sleep;

/// How often the agents at work are looked at while somebody is there to see it.
const PACE: Duration = Duration::from_secs(1);
/// And while nobody is: often enough for the memory, which they can fill all the same.
const UNSEEN: Duration = Duration::from_secs(5);
/// How long the processors are watched to say how busy they are.
const GLANCE: Duration = Duration::from_millis(200);

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, _| list(ctx.app));
    routes.call::<Usage, _>(|ctx, _| usage(ctx.app));
    routes.call::<Machine, _>(|ctx, _| snapshot(ctx.app));
    routes.call::<Memory, _>(|ctx, _| memory(ctx.app));
    routes.call::<KillTree, _>(|Ctx { app, .. }, asked| async move {
        let agent = measured(app, false).await?.into_iter().find(|agent| agent.thread.id == asked.thread_id);
        // The turn it works on ends with it, as when an agent ends by itself.
        agent.as_ref().inspect(|agent| app.host.kill(agent.measure.child, Duration::ZERO));
        Ok(KillTreeAnswer { killed: agent.map_or(0, |agent| agent.measure.load.processes) })
    });
}

/// The agent of a conversation, and what it uses.
struct Agent {
    thread: Thread,
    program: String,
    measure: Measure,
}

/// Every agent there is, the busiest first, with the processes `inside` of it or without.
async fn measured(app: &'static App, inside: bool) -> Result<Vec<Agent>> {
    let inside = match inside {
        true => app.read(|view| view.rows::<Run>("", []))?.into_iter().map(|run| run.child).collect(),
        false => vec![],
    };
    let mut measures: HashMap<_, _> =
        app.host.measure(inside).await.into_iter().map(|measure| (measure.child, measure)).collect();
    let mut agents = app.read(|view| {
        let mut agents = vec![];
        for run in view.rows::<Run>("", [])? {
            if let Some(measure) = measures.remove(&run.child) {
                agents.push(Agent { thread: view.get(run.thread)?, program: run.session.program, measure });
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
    let row = |Agent { thread, program, measure }| ThreadResources {
        thread_id: thread.id,
        title: thread.title,
        status: thread.status,
        live: live(app, thread.id, program, &measure),
        load: shown(measure.load),
    };
    Ok(measured(app, true).await?.into_iter().map(row).collect())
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

async fn usage(app: &'static App) -> Result<Snapshot> {
    let row = |Agent { thread, measure, .. }: Agent| AgentUsage {
        thread_id: thread.id,
        title: thread.title,
        provider_id: thread.provider_id,
        model: thread.model,
        status: thread.status,
        project_id: thread.project_id,
        parent_thread_id: thread.parent_thread_id,
        load: shown(measure.load),
        disk: Bytes::default(),
        network: Bytes::default(),
    };
    Ok(Snapshot { sampled_at: Time::now(), agents: measured(app, false).await?.into_iter().map(row).collect() })
}

async fn agent_bytes(app: &'static App) -> Result<u64> {
    Ok(measured(app, false).await?.iter().map(|agent| agent.measure.load.memory).sum())
}

async fn snapshot(app: &'static App) -> Result<MachineSnapshot> {
    let before = machine::times();
    sleep(GLANCE).await;
    let percent = before.zip(machine::times()).and_then(|(before, now)| {
        let (idle, total) = (now.idle.saturating_sub(before.idle), now.total.saturating_sub(before.total));
        (total > 0).then(|| (1000.0 * (1.0 - idle as f64 / total as f64)).round().max(0.0) / 10.0)
    });
    let memory = machine::memory();
    let disks = machine::disks().into_iter();
    Ok(MachineSnapshot {
        sampled_at: Time::now(),
        hostname: server::machine_name(),
        os: OS.into(),
        os_label: machine::label(),
        cpu: Processor {
            model: machine::processor(),
            cores: available_parallelism().map_or(1, |cores| cores.get()),
            percent,
        },
        memory: MachineMemory {
            total_bytes: memory.map_or(0, |memory| memory.total),
            available_bytes: memory.and_then(|memory| memory.available),
            agent_bytes: agent_bytes(app).await?,
        },
        gpus: None,
        agent_gpu: None,
        volumes: disks.map(|disk| Volume { name: disk.name, total_bytes: disk.total, free_bytes: disk.free }).collect(),
    })
}

async fn memory(app: &'static App) -> Result<MemoryStatus> {
    let agents = measured(app, false).await?;
    let used = agents.iter().map(|agent| agent.measure.load.memory);
    let (limits, available_bytes) = memory::now(&app.read(|view| settings(view))?);
    let state = memory::state(&limits, used.clone(), available_bytes);
    Ok(MemoryStatus { state, agent_bytes: used.sum(), available_bytes, limits })
}
