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
}

impl Pane for Trace {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, Get>(GetParams { thread_id: asks.thread, limit: Some(MOST) }, |pane, known, _| {
            pane.known = Some(known);
            pane.revision += 1;
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let record = told.read().map(|Started(record)| record);
        let Ok(record) = record.or_else(|_| told.read().map(|Exited(record)| record)) else {
            return;
        };
        let Some(Ok(known)) = self.known.as_mut().filter(|_| record.thread_id == asks.thread) else {
            return;
        };
        match known.iter_mut().find(|one| (one.pid, one.started_at) == (record.pid, record.started_at)) {
            Some(one) => *one = record,
            None => known.push(record),
        }
        self.revision += 1;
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
