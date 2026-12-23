//! What keeps the agents from filling the memory of this machine.
//!
//! Three limits: what one conversation may use, what all of them may together, and what the machine keeps free. Once
//! one of them is passed, the heaviest process an agent started is ended with all that it started itself, and that
//! agent is told why. An agent itself is never ended.
//!
//! Only what works for a conversation counts here, and only that is ended: never the shell of a person, nor a sign-in.
//!
//! This is a look at a time, not a wall. What fills the memory faster than the next look comes is not stopped here:
//! only Windows refuses it more by itself, at the [walls]. Nothing is protected on a system that does not say what a
//! process uses, and what runs on after a turn is looked at only while some other turn works.

mod noted;
mod throttle;
mod words;

pub use noted::{before_prompt, of};

use crate::{
    App,
    error::Result,
    logs::story,
    turns::{Run, tell},
};
use agents::{Command, Prompt};
use api::{
    ThreadId, Time,
    logs::Level,
    resources::{MemoryLimits, MemoryState},
    settings::Settings,
    trace::{Limit, MemoryEvent, MemoryNews},
};
use host::{ChildId, Measure, Process, machine};
use serde_json::json;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use throttle::Throttle;
use words::{name, said};

const MB: u64 = 1 << 20;
/// How long the memory of what was ended takes to come back, before another one is.
const REST: Duration = Duration::from_secs(3);
/// How long an agent that started nothing worth ending is left alone.
const LEFT_ALONE: Duration = Duration::from_secs(60);
/// An agent that starts the same program again each time it is ended needs it: after so many times it keeps it, until
/// the memory was enough for `LEFT_ALONE`.
const REPEATED: u8 = 3;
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

/// Who has to give, unless it is `left` alone: every conversation over its own share, or else the heaviest of all.
fn excess(
    limits: &MemoryLimits,
    used: &[(ChildId, u64)],
    free: Option<u64>,
    left: impl Fn(ChildId) -> bool,
) -> Vec<Excess> {
    let [quota, budget, reserve] =
        [limits.thread_memory_cap_mb, limits.budget_mb, limits.memory_reserve_mb].map(|limit| limit * MB);
    let over: Vec<_> = used.iter().filter(|(child, bytes)| *bytes > quota && !left(*child)).collect();
    if !over.is_empty() {
        return over
            .iter()
            .map(|(child, _)| Excess { child: *child, limit: Limit::ThreadQuota, bytes: quota })
            .collect();
    }
    let Some((child, most)) = used.iter().max_by_key(|(_, bytes)| *bytes).copied().filter(|(child, _)| !left(*child))
    else {
        return vec![];
    };
    if used.iter().map(|(_, bytes)| bytes).sum::<u64>() > budget {
        return vec![Excess { child, limit: Limit::Budget, bytes: budget }];
    }
    let is_short = free.is_some_and(|free| free < reserve) && most >= floor(reserve);
    if is_short { vec![Excess { child, limit: Limit::Machine, bytes: reserve }] } else { vec![] }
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
    /// Until when no agent gives for the machine, for the browser just did.
    rests: Option<Instant>,
    /// Until when an agent is left alone.
    left_alone: HashMap<ChildId, Instant>,
    ended: HashMap<ChildId, Ended>,
    throttles: HashMap<ChildId, Throttle>,
}

/// What was ended last in a conversation.
#[derive(Debug)]
struct Ended {
    program: String,
    limit: Limit,
    times: u8,
    /// Since when the memory is enough.
    calm: Option<Instant>,
}

impl Guard {
    /// Ends what has to be ended after a look at the agents, one process of each at a time.
    pub async fn check(
        &mut self,
        app: &'static App,
        settings: &Settings,
        runs: &[Run],
        measures: &[Measure],
    ) -> Result<()> {
        let agents: Vec<_> = measures
            .iter()
            .filter_map(|measure| Some((runs.iter().find(|run| run.child == measure.child)?, measure)))
            .collect();
        self.slowed(app, &agents)?;
        let (limits, free) = now(settings);
        let used: Vec<_> = agents.iter().map(|(_, it)| (it.child, it.load.memory)).collect();
        let state = state(&limits, used.iter().map(|(_, bytes)| *bytes), free);
        self.turn(app, state, used.iter().map(|(_, bytes)| bytes).sum(), free);
        let now = Instant::now();
        self.forget(now, state, limits.thread_memory_cap_mb * MB, &used);
        if state == MemoryState::Ok {
            return Ok(());
        }
        // Before anything that an agent runs. What it gives shows a little later.
        let is_short = free.is_some_and(|free| free < limits.memory_reserve_mb * MB);
        if is_short && self.rests.is_none_or(|until| until <= now) && crate::browser::gives_memory(app).await {
            self.rests = Some(now + REST);
        }
        let free = free.filter(|_| self.rests.is_none_or(|until| until <= now));
        let over = excess(&limits, &used, free, |child| self.left_alone.contains_key(&child));
        if over.is_empty() {
            return Ok(());
        }
        let inside = app.host.measure(over.iter().map(|excess| excess.child).collect()).await;
        for excess in over {
            let run = runs.iter().find(|run| run.child == excess.child);
            let Some((run, agent)) = run.zip(inside.iter().find(|agent| agent.child == excess.child)) else { continue };
            let Some(process) = victim(agent, excess) else {
                let why = "Over a memory limit, and its agent started nothing that could be ended".into();
                let event = ("memory-guard", "memory.nothing-killable");
                story::about(run.thread, Level::Warn, event, why, json!({ "limitMb": excess.bytes / MB }));
                self.left_alone.insert(excess.child, now + LEFT_ALONE);
                continue;
            };
            if !self.may_end(run, process, excess.limit, now) {
                continue;
            }
            app.host.end(excess.child, process.pid, process.since);
            let what = MemoryNews::Killed { reason: excess.limit, limit_bytes: excess.bytes };
            told(app, run, Some(process), Some(process.memory), what)?;
        }
        Ok(())
    }

    pub fn is_critical(&self) -> bool {
        self.critical
    }

    /// Whether a program may be ended once more. Its agent then rests either way.
    fn may_end(&mut self, run: &Run, process: &Process, limit: Limit, now: Instant) -> bool {
        let program = name(&process.program);
        let ended = self.ended.entry(run.child).or_insert_with(|| Ended {
            program: program.into(),
            limit,
            times: 0,
            calm: None,
        });
        if ended.program != program {
            *ended = Ended { program: program.into(), limit, times: 0, calm: None };
        }
        ended.limit = limit;
        ended.times += 1;
        if ended.times <= REPEATED {
            self.left_alone.insert(run.child, now + REST);
            return true;
        }
        self.left_alone.insert(run.child, now + LEFT_ALONE);
        if ended.times == REPEATED + 1 {
            let why = format!("{program} was stopped {REPEATED} times in a row and started again: it is left running");
            let event = ("memory-guard", "memory.left-running");
            story::about(run.thread, Level::Warn, event, why, json!({ "exe": program, "pid": process.pid }));
        }
        // It is said once, and counting on would end where it began.
        ended.times = REPEATED + 1;
        false
    }

    /// Lets go of what is over: the rests, the agents that are gone, and what was ended once the memory is enough again.
    fn forget(&mut self, now: Instant, state: MemoryState, quota: u64, used: &[(ChildId, u64)]) {
        self.left_alone.retain(|_, until| *until > now);
        self.ended.retain(|child, ended| {
            let Some((_, bytes)) = used.iter().find(|(known, _)| known == child) else { return false };
            let is_calm = state == MemoryState::Ok || ended.limit == Limit::ThreadQuota && *bytes <= quota;
            ended.calm = is_calm.then(|| ended.calm.unwrap_or(now));
            ended.calm.is_none_or(|since| now - since < LEFT_ALONE)
        });
    }

    /// Tells of the agents that the system slows down.
    fn slowed(&mut self, app: &'static App, agents: &[(&Run, &Measure)]) -> Result<()> {
        self.throttles.retain(|child, _| agents.iter().any(|(run, _)| run.child == *child));
        for (run, agent) in agents {
            let Some(held) = machine::held(agent.pid) else { continue };
            let (now, most, used) = (Instant::now(), held.most, held.used);
            let is_due = match self.throttles.get_mut(&run.child) {
                Some(throttle) => throttle.hears(held, now),
                None => {
                    self.throttles.insert(run.child, Throttle::new(held, now));
                    false
                }
            };
            if is_due {
                told(app, run, None, Some(used), MemoryNews::Throttled { limit_bytes: most })?;
            }
        }
        Ok(())
    }

    /// Says when the memory gets short, and when it was not for two looks.
    fn turn(&mut self, app: &App, state: MemoryState, used: u64, free: Option<u64>) {
        let is_over = state == MemoryState::Critical;
        self.calm = if is_over { 0 } else { self.calm.saturating_add(1) };
        if is_over == self.critical || !is_over && self.calm < 2 {
            return;
        }
        self.critical = is_over;
        let (level, word) = if is_over { (Level::Warn, "critical") } else { (Level::Info, "ok") };
        let left = free.map_or_else(|| "an unknown amount".into(), |free| format!("{} MB", free / MB));
        let message =
            format!("Memory pressure is now {word}: agents use {} MB, the machine has {left} available", used / MB);
        let data = json!({ "state": word, "agentMb": used / MB, "availableMb": free.map(|free| free / MB) });
        story::told(level, "memory-guard", "memory.pressure", message, data);
        app.hub.lock().emit(&MemoryEvent {
            thread_id: None,
            pid: None,
            exe: None,
            bytes: None,
            state,
            at: Time::now(),
            anchor: None,
            what: MemoryNews::Pressure,
        });
    }
}

/// The system refused memory to what an agent runs, at one of the [walls].
pub fn refused(app: &'static App, thread: ThreadId, all: bool) -> Result<()> {
    let Some(run) = app.read(|view| view.find::<Run>(thread))? else { return Ok(()) };
    told(app, &run, None, None, if all { MemoryNews::Budget } else { MemoryNews::ThreadCap })
}

/// Tells the person, the log and the agent what happened to it for want of memory, and why.
fn told(app: &'static App, run: &Run, process: Option<&Process>, bytes: Option<u64>, what: MemoryNews) -> Result<()> {
    let thread = run.thread;
    let event = MemoryEvent {
        thread_id: Some(thread),
        pid: process.map(|process| process.pid),
        exe: process.map(|process| process.program.clone()),
        bytes,
        state: MemoryState::Critical,
        at: Time::now(),
        anchor: None,
        what,
    };
    let Some((kind, message, data, text)) = said(&event) else { return Ok(()) };
    story::about(thread, Level::Warn, ("memory-guard", kind), message, data);
    app.write(|tx| {
        tx.emit(&event);
        let works = tx.find::<Run>(thread)?.is_some_and(|now| now.child == run.child && now.turn.is_some());
        noted::note(tx, thread, event, (!works).then(|| text.clone()))?;
        if works {
            tell(tx, thread, &Command::Steer(Prompt { text, attachments: vec![], added: None }))?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let over = excess(&limits, &used, Some(free * MB), |child| left.contains(&child));
            over.into_iter().map(|it| (it.child, it.limit)).collect::<Vec<_>>()
        };
        let own = Limit::ThreadQuota;
        assert_eq!(who(&[(1, 500), (2, 400)], 900, &[]), []);
        assert_eq!(who(&[(1, 700), (2, 650), (3, 10)], 900, &[]), [(1, own), (2, own)]);
        assert_eq!(who(&[(1, 700), (2, 650)], 900, &[1]), [(2, own)]);
        assert_eq!(who(&[(1, 550), (2, 500)], 900, &[]), [(1, Limit::Budget)]);
        assert_eq!(who(&[(1, 550), (2, 500)], 900, &[1]), [], "a lighter one does not pay for it");
        assert_eq!(who(&[(1, 300), (2, 100)], 700, &[]), [(1, Limit::Machine)]);
        assert_eq!(who(&[(1, 90), (2, 80)], 700, &[]), [], "something else fills the machine");
        assert_eq!(who(&[], 700, &[]), []);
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
