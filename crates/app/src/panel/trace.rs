//! The programs a conversation started: those that run, then those that ended.

use super::{
    Asks, Pane,
    page::{Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    order::State,
    texts::{AT_WORK, NO_LONGER, Text},
};
use api::{
    resources::ProcessRecord,
    trace::{Exited, Get, GetParams, Started},
};
use client::Told;
use egui::Ui;

const NO_PROCESSES: Text =
    Text("This conversation started no process.", "Cette conversation n'a lancé aucun processus.");
const MOST: usize = 400;

#[derive(Default)]
pub struct Trace {
    page: Page,
    revision: u64,
    known: Option<Result<Vec<ProcessRecord>, String>>,
    /// What was told since the list was asked for: that one may have been read before.
    since: Option<Vec<ProcessRecord>>,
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
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let record = told.read().map(|Started(record)| record);
        if let Ok(record) = record.or_else(|_| told.read().map(|Exited(record)| record))
            && record.thread_id == asks.thread
        {
            self.learn(record);
        }
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        self.page.show(ui, view, self.revision, orders, |rows| {
            let known = match &self.known {
                Some(Ok(known)) => known,
                other => {
                    return rows.missing(other.as_ref().and_then(|known| known.as_ref().err()));
                }
            };
            if known.is_empty() {
                return rows.none(words.say(NO_PROCESSES));
            }
            let (mut running, mut over): (Vec<_>, Vec<_>) = known.iter().partition(|one| one.exited_at.is_none());
            for (name, all) in [(words.say(AT_WORK), &mut running), (words.say(NO_LONGER), &mut over)] {
                all.sort_by_key(|one| std::cmp::Reverse(one.started_at.0));
                if !all.is_empty() && rows.section(name, all.len()) {
                    all.iter().for_each(|one| process(rows, view, one));
                }
            }
        });
    }
}

fn process(rows: &mut Rows, view: &View, one: &ProcessRecord) {
    let words = view.set.words;
    let failed = one.exit_code.filter(|code| *code != 0);
    let took = one.exited_at.map(|at| words.lasted((at.0 - one.started_at.0) as f32 / 1000.0));
    let line = one.command_line.clone().unwrap_or_else(|| one.exe.clone());
    let code = failed.map(|code| code.to_string());
    let memory = one.peak_memory_bytes.map(|bytes| format!("{} MB", bytes / 1_000_000));
    let cpu = one.cpu_ms.map(|spent| format!("CPU {}", words.lasted(spent as f32 / 1000.0)));
    // How long it lasted and what it took are why a person opens this.
    let used = [memory.clone(), cpu.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let details = [Some(format!("PID {}", one.pid)), cpu, memory, code.clone()].into_iter().flatten();
    rows.row(Row {
        title: super::files::split(&one.exe).0.into(),
        after: used,
        under: line.clone(),
        state: failed.map(|_| State::Failed),
        end: [code, took].into_iter().flatten().collect::<Vec<_>>().join(", "),
        since: one.exited_at.is_none().then_some(one.started_at),
        tip: format!("{}\n{line}", details.collect::<Vec<_>>().join(", ")),
        ..Row::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{ThreadId, Time};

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
}
