//! What keeps the agents from filling the memory of this machine.
//!
//! Three limits: what one conversation may use, what all of them may together, and what the machine keeps free. Once
//! one of them is passed, the heaviest process an agent started is ended with all that it started itself, and that
//! agent is told why. An agent itself is never ended.
//!
//! This is a look at a time, not a wall. What fills the memory faster than the next look comes is not stopped here:
//! only Windows refuses it more by itself, at the [walls]. Nothing is protected on
//! a system that does not say what a process uses, and what runs on after a turn is looked at only while some other
//! turn works.

use crate::{
    App,
    error::{Result, log},
    turns::{Run, tell},
};
use agents::{Command, Prompt};
use api::{
    ThreadId, Time,
    resources::{MemoryLimits, MemoryState},
    settings::Settings,
    trace::{Limit, MemoryEvent, MemoryNews},
};
use host::{ChildId, Measure, Process, machine};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const MB: u64 = 1 << 20;
/// How long the memory of what was ended takes to come back, before another one is.
const REST: Duration = Duration::from_secs(3);
/// How long an agent that started nothing worth ending is left alone.
const LEFT_ALONE: Duration = Duration::from_secs(60);
/// How long, in milliseconds, an agent takes to be all there.
const BIRTH: u64 = 3000;
/// A conversation that uses less than this, or an eighth of the reserve, is not what fills the machine.
const FLOOR: u64 = 256 * MB;

/// What the person allows the agents, on a machine with `total` megabytes. All zero: no protection.
pub fn limits(settings: &Settings, total: u64) -> MemoryLimits {
    if !settings.memory_protection {
        return MemoryLimits::default();
    }
    let or = |chosen: u32, usual: u64| if chosen > 0 { chosen.into() } else { usual };
    let budget_mb = total * u64::from(settings.agent_memory_budget_percent.0) / 100;
    MemoryLimits {
        budget_mb,
        thread_memory_cap_mb: or(settings.thread_memory_cap_mb.0, budget_mb / 2).min(budget_mb),
        memory_reserve_mb: or(settings.memory_reserve_mb.0, (total / 10).max((total / 4).min(3072))),
    }
}

/// The limits on this machine, and what it has free.
pub fn now(settings: &Settings) -> (MemoryLimits, Option<u64>) {
    let machine = machine::memory();
    (limits(settings, machine.map_or(0, |memory| memory.total / MB)), machine.and_then(|memory| memory.available))
}

/// Where a system that can refuses more memory to one conversation, and to all of them. A tenth further than where the
/// guard acts, which can tell why and picks what is ended.
pub fn walls(settings: &Settings) -> [Option<u64>; 2] {
    let (limits, _) = now(settings);
    let whole = machine::memory().map_or(0, |memory| memory.total);
    let wall = |megabytes: u64| Some(megabytes * MB / 10 * 11).filter(|most| *most > 0);
    [wall(limits.thread_memory_cap_mb), wall(limits.budget_mb).map(|most| most.min(whole / 10 * 9))]
}

/// A limit that was passed, in bytes, and the agent that has to give something back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Excess {
    child: ChildId,
    limit: Limit,
    bytes: u64,
}

/// Whether what the agents use, or what the machine has left, is past a limit.
pub fn state(limits: &MemoryLimits, used: impl Iterator<Item = u64> + Clone, free: Option<u64>) -> MemoryState {
    let over = used.clone().any(|bytes| bytes > limits.thread_memory_cap_mb * MB)
        || used.sum::<u64>() > limits.budget_mb * MB
        || free.is_some_and(|free| free < limits.memory_reserve_mb * MB);
    if over && *limits != MemoryLimits::default() { MemoryState::Critical } else { MemoryState::Ok }
}

/// Who has to give, unless it is `left` alone.
fn excess(
    limits: &MemoryLimits,
    used: &[(ChildId, u64)],
    free: Option<u64>,
    left: impl Fn(ChildId) -> bool,
) -> Option<Excess> {
    let [quota, budget, reserve] =
        [limits.thread_memory_cap_mb, limits.budget_mb, limits.memory_reserve_mb].map(|limit| limit * MB);
    let heaviest = |of: &mut dyn Iterator<Item = &(ChildId, u64)>| of.max_by_key(|(_, bytes)| *bytes).copied();
    if let Some((child, _)) = heaviest(&mut used.iter().filter(|(child, bytes)| *bytes > quota && !left(*child))) {
        return Some(Excess { child, limit: Limit::ThreadQuota, bytes: quota });
    }
    let (child, most) = heaviest(&mut used.iter()).filter(|(child, _)| !left(*child))?;
    if used.iter().map(|(_, bytes)| bytes).sum::<u64>() > budget {
        return Some(Excess { child, limit: Limit::Budget, bytes: budget });
    }
    let short = free.is_some_and(|free| free < reserve) && most >= floor(reserve);
    short.then_some(Excess { child, limit: Limit::Machine, bytes: reserve })
}

fn floor(reserve: u64) -> u64 {
    FLOOR.min(reserve / 8)
}

/// Whether a process is the agent, or what a launcher of it started at once: its real program, and its own helpers.
fn is_agent(agent: &Measure, process: &Process) -> bool {
    process.pid == agent.pid || process.since < agent.since + BIRTH
}

/// The heaviest process an agent started, unless all of them together are not what fills the machine.
fn victim(agent: &Measure, excess: Excess) -> Option<&Process> {
    let started = agent.inside.iter().filter(|it| it.ended.is_none() && !is_agent(agent, it));
    let worth = excess.limit != Limit::Machine
        || started.clone().map(|process| process.memory).sum::<u64>() >= floor(excess.bytes);
    started.max_by_key(|process| process.memory).filter(|_| worth)
}

#[derive(Default)]
pub struct Guard {
    critical: bool,
    /// How many looks in a row found nothing over a limit.
    calm: u8,
    rests: Option<Instant>,
    left_alone: HashMap<ChildId, Instant>,
}

impl Guard {
    /// Ends what has to be ended after a look at the agents, one process at a time.
    pub async fn check(
        &mut self,
        app: &'static App,
        settings: &Settings,
        runs: &[Run],
        measures: &[Measure],
    ) -> Result<()> {
        let (limits, free) = now(settings);
        let used: Vec<_> = measures.iter().map(|it| (it.child, it.load.memory)).collect();
        let state = state(&limits, used.iter().map(|(_, bytes)| *bytes), free);
        self.turn(app, state);
        let now = Instant::now();
        self.left_alone.retain(|_, until| *until > now);
        if state == MemoryState::Ok || self.rests.is_some_and(|until| until > now) {
            return Ok(());
        }
        // Before anything that an agent runs.
        let is_short = free.is_some_and(|free| free < limits.memory_reserve_mb * MB);
        if is_short && crate::browser::gives_memory(app).await {
            self.rests = Some(now + REST);
            return Ok(());
        }
        let Some(excess) = excess(&limits, &used, free, |child| self.left_alone.contains_key(&child)) else {
            return Ok(());
        };
        let Some(run) = runs.iter().find(|run| run.child == excess.child) else { return Ok(()) };
        let inside = app.host.measure(vec![excess.child]).await;
        let Some(agent) = inside.iter().find(|agent| agent.child == excess.child) else { return Ok(()) };
        let Some(process) = victim(agent, excess) else {
            log!("{}: over a memory limit, and its agent started nothing that could be ended", run.thread);
            self.left_alone.insert(excess.child, now + LEFT_ALONE);
            return Ok(());
        };
        app.host.end(excess.child, process.pid, process.since);
        self.rests = Some(now + REST);
        told(app, run, process, excess)
    }

    pub fn is_critical(&self) -> bool {
        self.critical
    }

    /// Says when the memory gets short, and when it was not for two looks.
    fn turn(&mut self, app: &App, state: MemoryState) {
        let is_over = state == MemoryState::Critical;
        self.calm = if is_over { 0 } else { self.calm.saturating_add(1) };
        if is_over == self.critical || !is_over && self.calm < 2 {
            return;
        }
        self.critical = is_over;
        app.hub.lock().emit(&event(None, state, MemoryNews::Pressure));
    }
}

/// Tells the person and the agent what was ended, and why.
fn told(app: &'static App, run: &Run, process: &Process, excess: Excess) -> Result<()> {
    let why = match excess.limit {
        Limit::ThreadQuota => "this conversation used more than its share of the memory",
        Limit::Budget => "the agents used more than their share of the memory together",
        Limit::Machine => "this machine had less memory left than it keeps free",
    };
    let name = process.program.rsplit(['/', '\\']).next().unwrap_or_default();
    let fact = format!(
        "Boite stopped {name} (process {}, {} MB): {why} ({} MB)",
        process.pid,
        process.memory / MB,
        excess.bytes / MB
    );
    let what = MemoryNews::Killed { reason: excess.limit, limit_bytes: excess.bytes };
    tell_both(
        app,
        run,
        &fact,
        MemoryEvent {
            pid: Some(process.pid),
            exe: Some(process.program.clone()),
            bytes: Some(process.memory),
            ..event(Some(run.thread), MemoryState::Critical, what)
        },
    )
}

/// The system refused memory to what an agent runs, at one of the [walls].
pub fn refused(app: &'static App, thread: ThreadId, all: bool) -> Result<()> {
    let (what, who) = if all {
        (MemoryNews::Budget, "the agents reached the memory they may use together")
    } else {
        (MemoryNews::ThreadCap, "this conversation reached the memory it may use")
    };
    let Some(run) = app.read(|view| view.find::<Run>(thread))? else { return Ok(()) };
    let event = event(Some(thread), MemoryState::Critical, what);
    tell_both(app, &run, &format!("Memory was refused to a program of yours: {who}"), event)
}

fn event(thread_id: Option<ThreadId>, state: MemoryState, what: MemoryNews) -> MemoryEvent {
    MemoryEvent { thread_id, pid: None, exe: None, bytes: None, state, at: Time::now(), what }
}

fn tell_both(app: &'static App, run: &Run, fact: &str, event: MemoryEvent) -> Result<()> {
    let thread = run.thread;
    log!("{thread}: {fact}");
    app.write(|tx| {
        tx.emit(&event);
        let works = tx.find::<Run>(thread)?.is_some_and(|now| now.child == run.child && now.turn.is_some());
        if works {
            let text = format!(
                "[Boite memory guard] {fact}. Do not run it again as it was: ask it for less at a time, for example \
                 `cargo build -j 2`, close the servers you started, and run one heavy job at a time."
            );
            tell(tx, thread, &Command::Steer(Prompt { text, attachments: vec![], added: None }))?;
        }
        Ok(())
    })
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

    #[test]
    fn the_heaviest_gives_back_what_is_over_a_limit() {
        let limits = MemoryLimits { budget_mb: 1000, thread_memory_cap_mb: 600, memory_reserve_mb: 800 };
        let who = |used: &[(ChildId, u64)], free: u64, left: &[ChildId]| {
            let used: Vec<_> = used.iter().map(|(child, mb)| (*child, mb * MB)).collect();
            excess(&limits, &used, Some(free * MB), |child| left.contains(&child)).map(|it| (it.child, it.limit))
        };
        assert_eq!(who(&[(1, 500), (2, 400)], 900, &[]), None);
        assert_eq!(who(&[(1, 700), (2, 650)], 900, &[]), Some((1, Limit::ThreadQuota)));
        assert_eq!(who(&[(1, 700), (2, 650)], 900, &[1]), Some((2, Limit::ThreadQuota)));
        assert_eq!(who(&[(1, 550), (2, 500)], 900, &[]), Some((1, Limit::Budget)));
        assert_eq!(who(&[(1, 550), (2, 500)], 900, &[1]), None, "a lighter one does not pay for it");
        assert_eq!(who(&[(1, 300), (2, 100)], 700, &[]), Some((1, Limit::Machine)));
        assert_eq!(who(&[(1, 90), (2, 80)], 700, &[]), None, "something else fills the machine");
        assert_eq!(who(&[], 700, &[]), None);
    }

    #[test]
    fn an_agent_is_never_what_is_ended() {
        let process = |pid, since, mb| Process { pid, since, memory: mb * MB, ..Process::default() };
        let agent = |inside| Measure { child: 1, pid: 10, since: 50_000, inside, ..Measure::default() };
        let over = |limit| Excess { child: 1, limit, bytes: 800 * MB };
        // Its launcher, then the real one, then a build and what that started.
        let busy = agent(vec![
            process(10, 50_000, 900),
            process(11, 50_400, 800),
            process(12, 60_000, 40),
            process(13, 61_000, 300),
        ]);
        assert_eq!(victim(&busy, over(Limit::ThreadQuota)).map(|it| it.pid), Some(13));
        assert_eq!(victim(&busy, over(Limit::Machine)).map(|it| it.pid), Some(13));
        let idle = agent(vec![process(10, 50_000, 900), process(12, 60_000, 40)]);
        assert_eq!(victim(&idle, over(Limit::Budget)).map(|it| it.pid), Some(12));
        assert_eq!(victim(&idle, over(Limit::Machine)), None, "ending it would give nothing back");
        assert_eq!(victim(&agent(vec![process(10, 50_000, 900)]), over(Limit::Budget)), None);
    }
}
