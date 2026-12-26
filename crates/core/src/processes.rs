//! What the agents have running: every process one starts, for as long as somebody looks at its conversation, and
//! always where the system tells of each (see [`host::FOLLOWS`]).
//!
//! The agent itself is written down as it [starts](begin) and as it [ends](end), looked at or not. The
//! [round of the agents](crate::resources::start) looks inside the others, and what it sees is written down only when
//! something started or ended. A conversation keeps its last [`MOST`] processes, those that run, and the agents that
//! work was given to; they are gone with it. Where the system tells nothing, one that lived between two looks was never
//! seen.

use crate::{
    App,
    error::Result,
    order,
    resources::whole,
    router::{Ctx, Routes},
    secrets::mask::Known,
    store::{Document, Tx},
    team::{self, programs},
    turns::{Run, prepared},
    veil::clean,
};
use api::{
    ThreadId, Time,
    resources::ProcessRecord,
    trace::{Exited, Get, MOST, Started},
};
use host::{Measure, Process};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// How much of its command line a process keeps: enough to tell two of them apart.
const LINE: usize = 400;
/// How far apart, in milliseconds, two readings of one start may be: the clock of the machine was set in between, or the
/// system counts from a second that it rounds.
pub const DRIFT: u64 = 2000;

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|Ctx { app, .. }, asked| async move {
        let thread = asked.thread_id;
        prepared::note(app, thread)?;
        let run = app.read(|view| view.find::<Run>(thread))?;
        let child = run.as_ref().map(|run| run.child);
        let measures = whole::measure(app, run.as_slice(), child.into_iter().collect()).await;
        // Where the system does not say what is inside, an agent that runs has nothing in it, not even itself.
        let mut looks = measures.iter().filter(|measure| !measure.inside.is_empty());
        let known = match looks.find(|measure| Some(measure.child) == child) {
            Some(measure) => follow(app, thread, measure)?,
            None => None,
        };
        let Trace(mut records) = known.map_or_else(|| app.read(|view| Trace::of(view, thread)), Ok)?;
        records.truncate(asked.limit.unwrap_or(MOST));
        Ok(records)
    });
}

/// The processes of a conversation, the last that started first.
#[derive(Default, Serialize, Deserialize)]
pub struct Trace(pub Vec<ProcessRecord>);

impl Document for Trace {
    const NAME: &'static str = "trace";
    type Id = ThreadId;
}

/// Writes down the agent itself, which can be over before anybody looks. `line` is all it was started with.
pub fn begin(tx: &mut Tx, thread: ThreadId, pid: u32, program: String, line: String) -> Result<()> {
    let mut trace = Trace::of(tx, thread)?;
    if trace.0.iter().any(|old| old.pid == pid && old.exited_at.is_none()) {
        return Ok(());
    }
    let process = Process { pid, program, line: Some(line), since: tx.now.0.cast_unsigned(), ..Process::default() };
    // No look has seen it yet: what it uses is not known.
    let record = ProcessRecord { cpu_ms: None, ..record(&tx.app.secrets.known, thread, &process) };
    trace.0.insert(0, record.clone());
    trace.trim();
    trace.put(tx, thread)?;
    tx.emit(&Started(record));
    Ok(())
}

/// Keeps the code the agent itself ended with, for the [note] that says it is gone.
pub fn end(tx: &mut Tx, thread: ThreadId, pid: u32, code: Option<i32>) -> Result<()> {
    let mut trace = Trace::of(tx, thread)?;
    if let Some(record) = trace.0.iter_mut().find(|record| record.pid == pid && record.exited_at.is_none()) {
        record.exit_code = code;
        trace.put(tx, thread)?;
    }
    Ok(())
}

/// An agent that no conversation has is over. It is only known here if somebody asked while it ran.
pub fn gone(tx: &mut Tx, thread: ThreadId, pid: u32) -> Result<()> {
    let mut trace = Trace::of(tx, thread)?;
    if let Some(record) = trace.0.iter_mut().find(|record| record.pid == pid && record.exited_at.is_none()) {
        record.exited_at = Some(tx.now);
        tx.emit(&Exited(record.clone()));
        trace.put(tx, thread)?;
    }
    Ok(())
}

/// [Notes](note) what a look at an agent shows, unless it is gone since.
pub fn follow(app: &'static App, thread: ThreadId, agent: &Measure) -> Result<Option<Trace>> {
    app.write(|tx| match tx.find::<Run>(thread)? {
        Some(run) if run.child == agent.child => note(tx, thread, &agent.inside).map(Some),
        _ => Ok(None),
    })
}

/// Writes down what a look at the agent of a conversation shows, and tells who watches it. None at all means that
/// the agent is gone, and all it started with it.
pub fn note(tx: &mut Tx, thread: ThreadId, seen: &[Process]) -> Result<Trace> {
    let mut trace = Trace::of(tx, thread)?;
    let (started, exited) = trace.take(&tx.app.secrets.known, thread, seen, tx.now);
    if started.iter().chain(&exited).any(programs::is_one) {
        team::changed(tx, thread);
    }
    if !(started.is_empty() && exited.is_empty()) {
        started.into_iter().for_each(|record| tx.emit(&Started(record)));
        exited.into_iter().for_each(|record| tx.emit(&Exited(record)));
        trace.put(tx, thread)?;
    }
    Ok(trace)
}

impl Trace {
    /// What started and what ended since the last look.
    fn take(
        &mut self,
        known: &Known,
        thread: ThreadId,
        seen: &[Process],
        now: Time,
    ) -> (Vec<ProcessRecord>, Vec<ProcessRecord>) {
        let (mut started, mut exited) = (vec![], vec![]);
        for old in &mut self.0 {
            let (was, is_new) = ((old.exited_at.is_some(), old.exe.clone()), old.cpu_ms.is_none());
            match seen.iter().find(|process| is_same(old, process)) {
                Some(process) => *old = ProcessRecord { started_at: old.started_at, ..record(known, thread, process) },
                None => old.exited_at = old.exited_at.or(Some(now)),
            }
            match (old.exited_at.is_some(), old.exe.clone()) {
                now if now == was => {}
                (true, _) => exited.push(old.clone()),
                // The first look at an agent says which file the name it was started with is.
                (false, _) if is_new => {}
                // It runs another program now, or a slower look had missed it.
                (false, _) => started.push(old.clone()),
            }
        }
        let mut fresh: Vec<_> = seen.iter().filter(|it| !self.0.iter().any(|old| is_same(old, it))).collect();
        order::by_key(&mut fresh, |process| (process.since, process.pid));
        for process in fresh {
            let record = record(known, thread, process);
            started.push(record.clone());
            exited.extend(record.exited_at.map(|_| record.clone()));
            self.0.insert(0, record);
        }
        self.trim();
        (started, exited)
    }

    /// Forgets the oldest. One that runs would be taken for a new one at the next look. The card of an agent stays as
    /// long as its conversation, and so does the shell that says which turn it is of. The agent of the conversation
    /// itself has no card, nor what an agent starts itself, and there can be one of each for every turn.
    fn trim(&mut self) {
        if self.0.len() <= MOST {
            return;
        }
        let others: HashSet<_> = self.0.iter().filter(|it| programs::read(it).is_none()).map(|it| it.pid).collect();
        let has_card = |record: &ProcessRecord| {
            record.parent_pid.is_some_and(|parent| others.contains(&parent)) && programs::is_one(record)
        };
        let stays = |record: &ProcessRecord| record.exited_at.is_none() || has_card(record);
        let parents: HashSet<_> = self.0.iter().filter(|it| stays(it)).filter_map(|it| it.parent_pid).collect();
        let mut newest = 0..MOST;
        self.0.retain(|record| newest.next().is_some() || stays(record) || parents.contains(&record.pid));
    }
}

fn is_same(record: &ProcessRecord, process: &Process) -> bool {
    record.pid == process.pid && record.started_at.0.cast_unsigned().abs_diff(process.since) < DRIFT
}

pub fn record(known: &Known, thread_id: ThreadId, process: &Process) -> ProcessRecord {
    ProcessRecord {
        pid: process.pid,
        parent_pid: process.parent,
        thread_id,
        exe: process.program.clone(),
        command_line: process.line.as_deref().map(|line| clean(&known.over(line), LINE)),
        started_at: Time(process.since.cast_signed()),
        exited_at: process.ended.map(|ended| Time(ended.at.cast_signed())),
        exit_code: process.ended.map(|ended| ended.code),
        cpu_ms: Some(process.busy),
        peak_memory_bytes: process.peak,
        io_bytes: process.moved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::Ended;

    #[test]
    fn a_look_says_what_started_and_what_ended() {
        let process = |pid, program: &str, since| Process { pid, program: program.into(), since, ..Process::default() };
        let mut trace = Trace::default();
        let thread = ThreadId::new();
        let mut look = |seen: &[Process], now| {
            let (started, exited) = trace.take(&Known::default(), thread, seen, Time(now));
            let told = |records: Vec<ProcessRecord>| records.into_iter().map(|it| (it.pid, it.exe)).collect::<Vec<_>>();
            let known = trace.0.iter().map(|it| (it.pid, it.exited_at.map(|at| at.0))).collect::<Vec<_>>();
            (told(started), told(exited), known)
        };
        let is = |pid, program: &str| (pid, program.to_string());
        let (agent, shell) = (process(1, "claude", 10_000), process(2, "sh", 20_000));

        let first = look(&[shell.clone(), agent.clone()], 21_000);
        assert_eq!(first, (vec![is(1, "claude"), is(2, "sh")], vec![], vec![(2, None), (1, None)]));
        // The same two, though the clock was set meanwhile.
        let same = look(&[Process { since: 10_900, ..agent.clone() }, shell.clone()], 22_000);
        assert_eq!((same.0, same.1), (vec![], vec![]));
        let became = look(&[agent.clone(), process(2, "cargo", 20_000)], 23_000);
        assert_eq!((became.0, became.1), (vec![is(2, "cargo")], vec![]));
        let gone = look(std::slice::from_ref(&agent), 24_000);
        assert_eq!(gone, (vec![], vec![is(2, "cargo")], vec![(2, Some(24_000)), (1, None)]));
        // A number is given again to another process, and one lived between two looks.
        let short = Process { ended: Some(Ended { at: 24_600, code: 1 }), ..process(3, "git", 24_500) };
        let again = look(&[agent, short, process(2, "node", 24_700)], 25_000);
        assert_eq!(again.0, [is(3, "git"), is(2, "node")]);
        assert_eq!(again.1, [is(3, "git")]);
        assert_eq!(again.2, [(2, None), (3, Some(24_600)), (2, Some(24_000)), (1, None)]);
        assert_eq!(look(&[], 26_000).1, [is(2, "node"), is(1, "claude")]);
    }

    #[test]
    fn only_the_last_ones_are_kept_and_no_secret_of_their_lines() {
        let mut trace = Trace::default();
        let line = "curl -H 'Authorization: Bearer sk-ant-api03-aaaaBBBBccccDDDDeeeeFFFFgggg' https://a.test";
        let many = (0..MOST as u32 + 5).map(|pid| Process {
            pid,
            since: u64::from(pid) * 10_000,
            line: Some(line.into()),
            ended: Some(Ended { at: u64::from(pid) * 10_000 + 1, code: 0 }),
            ..Process::default()
        });
        let known = Known::default();
        known.learn("SITE", "https://a.test");
        trace.take(&known, ThreadId::new(), &many.collect::<Vec<_>>(), Time(0));
        assert_eq!((trace.0.len(), trace.0[0].pid), (MOST, MOST as u32 + 4));
        let kept = trace.0[0].command_line.as_deref().unwrap();
        assert!(kept.starts_with("curl -H") && !kept.contains("BBBB") && !kept.contains("a.test"), "{kept}");
    }

    #[test]
    fn what_runs_and_what_an_agent_was_given_outlast_a_long_build() {
        let process = |pid, parent, line: &str| Process {
            pid,
            parent: Some(parent),
            program: line.split(' ').next().unwrap_or_default().into(),
            line: Some(line.into()),
            since: u64::from(pid) * 10_000,
            ..Process::default()
        };
        let over = |process: Process| Process { ended: Some(Ended { at: process.since + 1, code: 0 }), ..process };
        let agent = process(1, 0, "claude");
        let given = [over(process(2, 1, "sh -c 'codex exec fix'")), over(process(3, 2, "codex exec fix"))];
        let build = (0..2 * MOST as u32).map(|n| over(process(100 + n, 1, "cc")));
        let mut trace = Trace::default();
        let mut look = |seen: &[Process]| trace.take(&Known::default(), ThreadId::new(), seen, Time(0)).0.len();
        look(&[&[agent.clone()][..], &given].concat());
        look(&[agent.clone()].into_iter().chain(build).collect::<Vec<_>>());
        assert_eq!(look(&[agent]), 0, "the agent did not start again");
        assert_eq!(trace.0.len(), MOST + 3);
        assert_eq!(trace.0[MOST..].iter().map(|it| it.pid).collect::<Vec<_>>(), [3, 2, 1]);
    }

    #[test]
    fn one_agent_for_each_turn_does_not_fill_the_trace() {
        let mut trace = Trace::default();
        for pid in 1..=MOST as u32 + 5 {
            let agent = Process {
                pid,
                // The host started it, which is no process of the conversation, or the launcher of the agent did.
                parent: Some(if pid % 2 == 0 { pid - 1 } else { 9_999 }),
                program: "claude".into(),
                line: Some("claude --print --input-format stream-json".into()),
                since: u64::from(pid) * 10_000,
                ..Process::default()
            };
            trace.take(&Known::default(), ThreadId::new(), &[agent], Time(0));
        }
        assert_eq!((trace.0.len(), trace.0[0].pid), (MOST, MOST as u32 + 5));
    }
}
