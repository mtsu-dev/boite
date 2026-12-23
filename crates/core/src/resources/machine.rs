//! What this machine has, and how busy it is. Everyone who asks within a second is given the same reading.

use super::{Agent, everything};
use crate::{App, error::Result, server};
use api::{
    Time,
    resources::{AgentGpu, MachineGpu, MachineMemory, MachineSnapshot, Processor, Volume},
};
use host::machine::{self, Card, Gpus, Times};
use std::{
    env::consts::OS,
    thread::available_parallelism,
    time::{Duration, Instant},
};
use tokio::{sync::Mutex, time::sleep};

/// How long one reading is good for.
const FRESH: Duration = Duration::from_secs(1);
/// How long the processors are watched to say how busy they are, where the reading before is older than `STALE`.
const GLANCE: Duration = Duration::from_millis(200);
const STALE: Duration = Duration::from_secs(10);

/// The last reading. Whoever asks while one is made waits for it.
#[derive(Default)]
pub struct Reading(Mutex<Last>);

#[derive(Default)]
struct Last {
    told: Option<(Instant, MachineSnapshot)>,
    times: Option<(Instant, Times)>,
}

pub async fn snapshot(app: &'static App) -> Result<MachineSnapshot> {
    let mut last = app.watched.machine.0.lock().await;
    if let Some((at, told)) = &last.told
        && at.elapsed() < FRESH
    {
        return Ok(told.clone());
    }
    let agents = everything(app).await?;
    let processes: Vec<_> = agents.iter().flat_map(inside).collect();
    let (percent, gpus) = tokio::join!(busy(&mut last.times), machine::gpus(&processes));
    let memory = machine::memory();
    let disks = machine::disks().into_iter();
    let told = MachineSnapshot {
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
            agent_bytes: agents.iter().map(|agent| agent.load().memory_bytes).sum(),
        },
        agent_gpu: gpus.as_ref().and_then(|gpus| shares(gpus, &agents)),
        gpus: gpus.map(|gpus| gpus.cards.into_iter().map(shown).collect()),
        volumes: disks.map(|disk| Volume { name: disk.name, total_bytes: disk.total, free_bytes: disk.free }).collect(),
    };
    last.told = Some((Instant::now(), told.clone()));
    Ok(told)
}

fn inside(agent: &Agent) -> impl Iterator<Item = u32> {
    agent.measure.inside.iter().map(|process| process.pid)
}

/// How much of the busiest part of a card each conversation takes, where the system says it of its processes.
fn shares(gpus: &Gpus, agents: &[Agent]) -> Option<Vec<AgentGpu>> {
    let shares = gpus.shares.as_ref()?;
    let share = |agent: &Agent| {
        let percent = inside(agent).filter_map(|pid| shares.get(&pid)).copied().fold(0.0, f64::max);
        Some(AgentGpu { thread_id: agent.thread.as_ref()?.id, percent })
    };
    Some(agents.iter().filter_map(share).collect())
}

fn shown(card: Card) -> MachineGpu {
    let Card { name, percent, used, total } = card;
    MachineGpu { name, percent, memory_used_bytes: used, memory_total_bytes: total }
}

/// How busy the processors were since the last reading.
async fn busy(last: &mut Option<(Instant, Times)>) -> Option<f64> {
    if last.is_none_or(|(at, _)| at.elapsed() > STALE) {
        *last = machine::times().map(|times| (Instant::now(), times));
        sleep(GLANCE).await;
    }
    let now = machine::times()?;
    let (_, before) = last.replace((Instant::now(), now))?;
    let (idle, total) = (now.idle.saturating_sub(before.idle), now.total.saturating_sub(before.total));
    (total > 0).then(|| (1000.0 * (1.0 - idle as f64 / total as f64)).round().max(0.0) / 10.0)
}
