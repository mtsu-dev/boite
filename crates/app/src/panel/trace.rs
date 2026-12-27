//! The programs a conversation started, and what the machines of its group build for it: those that run come first.

mod lines;

use super::{Asks, Pane, page::Page, strip};
use crate::app::{Order, Shown, View};
use api::{
    Time,
    builds::{Ran, Run, Runs, RunsParams},
    resources::ProcessRecord,
    trace::{Exited, Get, GetParams, MOST, Started},
};
use client::Told;
use egui::{Rect, Ui};
use std::{collections::HashMap, time::Duration};

/// What the surface is told to read all again, by a name no program has.
const AGAIN: &str = "//again";

#[derive(Default)]
pub struct Trace {
    page: Page,
    revision: u64,
    known: Option<Result<Vec<ProcessRecord>, String>>,
    /// What was told since the list was asked for: that one may have been read before.
    since: Option<Vec<ProcessRecord>>,
    /// What the machines of the group run for it, the last asked first.
    builds: Vec<Run>,
    /// They were told since they were asked for: that is newer than the answer.
    told: bool,
}

impl Trace {
    fn answered(&mut self, known: Result<Vec<ProcessRecord>, String>) {
        self.known = Some(known);
        self.since.take().into_iter().flatten().for_each(|record| self.learn(record));
        self.revision += 1;
    }

    fn learn(&mut self, record: ProcessRecord) {
        if let Some(since) = &mut self.since {
            since.push(record.clone());
        }
        let Some(Ok(known)) = &mut self.known else { return };
        match known.iter_mut().find(|one| (one.pid, one.started_at) == (record.pid, record.started_at)) {
            // The list says more than what was told before it was read.
            Some(one) if one.exited_at.is_some() && record.exited_at.is_none() => {}
            Some(one) => *one = record,
            None => known.push(record),
        }
        self.revision += 1;
    }
}

impl Pane for Trace {
    fn ask(&mut self, asks: &Asks) {
        self.since = Some(vec![]);
        let which = GetParams { thread_id: asks.thread, limit: Some(MOST) };
        asks.ask::<Self, Get>(which, |pane, known, _| pane.answered(known));
        // Without a fleet there is none, and the programs are there without them.
        if asks.store.features.get("fleet").and_then(serde_json::Value::as_bool) == Some(true) {
            self.told = false;
            asks.ask::<Self, Runs>(RunsParams { thread_id: asks.thread }, |pane, runs, _| {
                if let Some(runs) = runs.ok().filter(|_| !pane.told) {
                    pane.builds = runs;
                    pane.revision += 1;
                }
            });
        }
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if let Ok(ran) = told.read::<Ran>() {
            if ran.thread_id == asks.thread {
                (self.builds, self.told) = (ran.runs, true);
                self.revision += 1;
            }
            return;
        }
        let record = told.read().map(|Started(record)| record);
        if let Ok(record) = record.or_else(|_| told.read().map(|Exited(record)| record))
            && record.thread_id == asks.thread
        {
            self.learn(record);
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if key == AGAIN {
            return self.ask(asks);
        }
        self.page.flip(key);
    }

    fn has_head(&self, _: &View) -> bool {
        true
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        strip::again(ui, view.set, room, AGAIN, orders);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let now = Time::now();
        let known = self.known.iter().flatten().flatten();
        let goes_on =
            known.filter(|one| one.exited_at.is_none()).count() + self.builds.iter().filter(|one| goes(one)).count();
        // What runs says for how long, by the second.
        let second = if goes_on > 0 { now.0 as u64 / 1000 } else { 0 };
        if goes_on > 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(1000 - now.0 as u64 % 1000));
        }
        self.page.show(ui, view, self.revision ^ (second << 16), orders, |rows| {
            let known = match &self.known {
                Some(Ok(known)) => known,
                other => {
                    return rows.missing(other.as_ref().and_then(|known| known.as_ref().err()));
                }
            };
            let load = match view.shown {
                Shown::Thread(thread) => view.store.thread(thread).and_then(|thread| thread.load),
                _ => None,
            };
            lines::load(rows, view, (known.len() + self.builds.len(), goes_on), load);
            lines::tracking(rows, view);
            if known.is_empty() && self.builds.is_empty() {
                return lines::nothing(rows);
            }
            self.builds.iter().for_each(|run| lines::build(rows, run, now));
            let (mut running, mut over): (Vec<_>, Vec<_>) = known.iter().partition(|one| one.exited_at.is_none());
            running.sort_by_key(|one| std::cmp::Reverse(one.started_at.0));
            over.sort_by_key(|one| std::cmp::Reverse(one.started_at.0));
            let all = running.into_iter().map(|one| (one, 1)).chain(folded(&over));
            all.for_each(|(one, runs)| lines::process(rows, one, runs, now));
        });
    }
}

/// Whether the group is not done with it.
fn goes(run: &Run) -> bool {
    matches!(&*run.state, "waits" | "runs")
}

/// Those that ended the same way after the same command are one line, that of the last one, with how many they were.
fn folded<'a>(over: &[&'a ProcessRecord]) -> Vec<(&'a ProcessRecord, usize)> {
    let (mut runs, mut known): (Vec<(&ProcessRecord, usize)>, HashMap<_, usize>) = (vec![], HashMap::new());
    for one in over {
        let at = *known.entry((&one.exe, &one.command_line, one.exit_code)).or_insert(runs.len());
        match runs.get_mut(at) {
            Some((_, count)) => *count += 1,
            None => runs.push((one, 1)),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::ThreadId;

    #[test]
    fn what_ends_while_the_list_is_on_its_way_is_over() {
        let thread_id = ThreadId::new();
        let one = |pid, exited_at: Option<i64>| ProcessRecord {
            pid,
            parent_pid: None,
            thread_id,
            exe: "bike".into(),
            command_line: None,
            started_at: Time(1),
            exited_at: exited_at.map(Time),
            exit_code: None,
            cpu_ms: None,
            peak_memory_bytes: None,
            io_bytes: None,
        };
        let mut trace = Trace { since: Some(vec![]), ..Trace::default() };
        // The list was read before the first ended, and after the second did.
        [one(1, Some(5)), one(2, None)].into_iter().for_each(|record| trace.learn(record));
        trace.answered(Ok(vec![one(1, None), one(2, Some(4))]));
        let ends = |trace: &Trace| -> Vec<_> {
            trace.known.iter().flatten().flatten().map(|one| one.exited_at.map(|at| at.0)).collect()
        };
        assert_eq!(ends(&trace), [Some(5), Some(4)]);
        trace.learn(one(3, None));
        assert_eq!(ends(&trace), [Some(5), Some(4), None], "it goes on after that");
    }

    #[test]
    fn the_same_command_that_ended_the_same_way_is_one_line() {
        let thread_id = ThreadId::new();
        let one = |pid, line: &str, exit_code| ProcessRecord {
            pid,
            parent_pid: None,
            thread_id,
            exe: "bike".into(),
            command_line: Some(line.into()),
            started_at: Time(1),
            exited_at: Some(Time(2)),
            exit_code: Some(exit_code),
            cpu_ms: None,
            peak_memory_bytes: None,
            io_bytes: None,
        };
        let all = [one(5, "bike a", 0), one(4, "bike b", 0), one(3, "bike a", 1), one(2, "bike a", 0)];
        let runs = folded(&all.iter().collect::<Vec<_>>());
        assert_eq!(runs.iter().map(|(one, count)| (one.pid, *count)).collect::<Vec<_>>(), [(5, 2), (4, 1), (3, 1)]);
    }
}
