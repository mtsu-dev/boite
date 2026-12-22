//! What agents cost. The host measures, and only when somebody asks or watches an agent work.

use crate::{
    App,
    error::Result,
    router::{Ctx, Routes},
    server,
    settings::settings,
    turns::Run,
};
use api::{
    ThreadId, Time,
    resources::{
        AgentUsage, Bytes, KillTree, KillTreeAnswer, List, Machine, MachineMemory, MachineSnapshot, Memory,
        MemoryLimits, MemoryState, MemoryStatus, ProcessRecord, Processor, Snapshot, ThreadResources, Usage, Volume,
    },
    settings::Settings,
    threads::{Load, LoadChanged, Thread},
};
use host::{Measure, machine};
use std::{collections::HashMap, env::consts::OS, thread::available_parallelism, time::Duration};
use tokio::time::sleep;

/// How often the agents at work are measured while somebody is there to see it.
const PACE: Duration = Duration::from_secs(1);
/// How long the processors are watched to say how busy they are.
const GLANCE: Duration = Duration::from_millis(200);

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, _| list(ctx.app));
    routes.call::<Usage, _>(|ctx, _| usage(ctx.app));
    routes.call::<Machine, _>(|ctx, _| snapshot(ctx.app));
    routes.call::<Memory, _>(|ctx, _| memory(ctx.app));
    routes.call::<KillTree, _>(|Ctx { app, .. }, asked| async move {
        let agent = measured(app).await?.into_iter().find(|agent| agent.thread.id == asked.thread_id);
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

/// Every agent there is, the busiest first.
async fn measured(app: &'static App) -> Result<Vec<Agent>> {
    let mut measures: HashMap<_, _> =
        app.host.measure().await.into_iter().map(|measure| (measure.child, measure)).collect();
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

/// Tells the load of the agents at work, for as long as one works and a client is connected.
pub fn start(app: &'static App) {
    tokio::spawn(async move {
        loop {
            let (stirred, wanted) = {
                let hub = app.hub.lock();
                (hub.stirred.clone(), hub.has_clients() && hub.live().threads().next().is_some())
            };
            if !wanted {
                stirred.notified().await;
                continue;
            }
            if let Err(error) = tell(app, app.host.measure().await) {
                crate::error::log!("what the agents use is not known: {error:?}");
            }
            sleep(PACE).await;
        }
    });
}

/// Passes on what each agent at work uses, where a person would see the difference.
fn tell(app: &'static App, measures: Vec<Measure>) -> Result<()> {
    let runs = app.read(|view| view.rows::<Run>("WHERE data ->> 'turn' IS NOT NULL", []))?;
    let mut hub = app.hub.lock();
    for Measure { child, load, .. } in measures {
        let Some(run) = runs.iter().find(|run| run.child == child) else { continue };
        let (thread, load) = (run.thread, shown(load));
        // A turn that ended meanwhile has nothing live left, and this must not bring it back.
        let Some(running) = hub.live().get(thread) else { continue };
        if running.load.is_none_or(|before| is_news(before, load)) {
            hub.live_mut().edit(thread).load = Some(load);
            hub.emit(&LoadChanged { thread_id: thread, load });
        }
    }
    Ok(())
}

fn shown(load: host::Load) -> Load {
    Load { processes: load.processes, cpu_percent: load.cpu_percent, memory_bytes: load.memory }
}

fn is_news(before: Load, now: Load) -> bool {
    before.processes != now.processes
        || (before.cpu_percent - now.cpu_percent).abs() > 1.0
        || before.memory_bytes.abs_diff(now.memory_bytes) > 1 << 20
}

async fn list(app: &'static App) -> Result<Vec<ThreadResources>> {
    let row = |Agent { thread, program, measure }| ThreadResources {
        thread_id: thread.id,
        title: thread.title,
        status: thread.status,
        live: vec![leader(thread.id, program, &measure)],
        load: shown(measure.load),
    };
    Ok(measured(app).await?.into_iter().map(row).collect())
}

fn leader(thread_id: ThreadId, exe: String, measure: &Measure) -> ProcessRecord {
    ProcessRecord {
        pid: measure.pid,
        parent_pid: None,
        thread_id,
        exe,
        command_line: None,
        started_at: Time(measure.since as i64),
        exited_at: None,
        exit_code: None,
        cpu_ms: None,
        peak_memory_bytes: None,
        io_bytes: None,
    }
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
    Ok(Snapshot { sampled_at: Time::now(), agents: measured(app).await?.into_iter().map(row).collect() })
}

async fn agent_bytes(app: &'static App) -> Result<u64> {
    Ok(measured(app).await?.iter().map(|agent| agent.measure.load.memory).sum())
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
        hostname: server::hostname(),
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
    let agent_bytes = agent_bytes(app).await?;
    let machine = machine::memory();
    let available_bytes = machine.and_then(|memory| memory.available);
    let limits = limits(&app.read(|view| settings(view))?, machine.map_or(0, |memory| memory.total >> 20));
    let over = limits.budget_mb > 0 && agent_bytes >> 20 > limits.budget_mb;
    let short = available_bytes.is_some_and(|free| free >> 20 < limits.memory_reserve_mb);
    let state = if over || short { MemoryState::Critical } else { MemoryState::Ok };
    Ok(MemoryStatus { state, agent_bytes, available_bytes, limits })
}

/// What the person allows the agents, on a machine with `total` megabytes.
fn limits(settings: &Settings, total: u64) -> MemoryLimits {
    let chosen = |name: &str| settings.more.get(name).and_then(serde_json::Value::as_u64).unwrap_or(0);
    if settings.more.get("memoryProtection") == Some(&false.into()) {
        return MemoryLimits::default();
    }
    let or = |chosen: u64, usual: u64| if chosen > 0 { chosen } else { usual };
    let budget_mb = total * chosen("agentMemoryBudgetPercent") / 100;
    MemoryLimits {
        budget_mb,
        thread_memory_cap_mb: or(chosen("threadMemoryCapMb"), budget_mb / 2).min(budget_mb),
        memory_reserve_mb: or(chosen("memoryReserveMb"), (total / 10).max((total / 4).min(3072))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_limits_follow_the_machine_and_the_settings() {
        let of = |settings, total| {
            let MemoryLimits { budget_mb, thread_memory_cap_mb, memory_reserve_mb } =
                limits(&serde_json::from_value(settings).unwrap(), total);
            (budget_mb, thread_memory_cap_mb, memory_reserve_mb)
        };
        assert_eq!(of(json!({ "agentMemoryBudgetPercent": 60 }), 64_000), (38_400, 19_200, 6400));
        assert_eq!(of(json!({ "agentMemoryBudgetPercent": 50 }), 8000), (4000, 2000, 2000));
        let chosen = json!({ "agentMemoryBudgetPercent": 50, "threadMemoryCapMb": 9000, "memoryReserveMb": 100 });
        assert_eq!(of(chosen, 16_000), (8000, 8000, 100));
        assert_eq!(of(json!({ "memoryProtection": false, "agentMemoryBudgetPercent": 60 }), 64_000), (0, 0, 0));
    }
}
