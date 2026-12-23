//! What this machine has, and how busy it is. Everyone who asks within a second is given the same reading.

use super::agents;
use crate::{App, error::Result, server};
use api::{
    Time,
    resources::{Gpu, MachineMemory, MachineSnapshot, Processor, Volume},
};
use host::machine::{self, Card, Times};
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
    let (percent, cards) = tokio::join!(busy(&mut last.times), machine::cards());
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
            agent_bytes: agents(app, false).await?.iter().map(|agent| agent.load().memory_bytes).sum(),
        },
        gpus: cards.map(|cards| cards.into_iter().map(shown).collect()),
        agent_gpu: None,
        volumes: disks.map(|disk| Volume { name: disk.name, total_bytes: disk.total, free_bytes: disk.free }).collect(),
    };
    last.told = Some((Instant::now(), told.clone()));
    Ok(told)
}

fn shown(card: Card) -> Gpu {
    let Card { name, percent, used, total } = card;
    Gpu { name, percent, memory_used_bytes: used, memory_total_bytes: total }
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
