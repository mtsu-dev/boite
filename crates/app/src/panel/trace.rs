//! The programs a conversation started: those that run, then those that ended.

use super::{
    Asks, Pane, Wish,
    page::{Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    diff::CODE,
    order::State,
    sheet::{Sheet, meta},
    texts::{AT_WORK, NO_LONGER, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
};
use api::{
    resources::ProcessRecord,
    trace::{Exited, Get, GetParams, MOST, Started},
};
use client::Told;
use egui::{Color32, Rect, Ui, pos2, vec2};
use std::collections::HashMap;

const NO_PROCESSES: Text =
    Text("This conversation started no process.", "Cette conversation n'a lancé aucun processus.");
const ALL_TRACKED: Text = Text("All child processes tracked", "Tous les processus enfants suivis");
const LIMITED: Text = Text("Limited process tracking", "Suivi des processus limité");
/// What this machine can see of the programs, by the reason that its core gives.
const REASONS: [(&str, Text); 4] = [
    (
        "jobs",
        Text(
            "Every process this conversation launches is reported as it starts and ends, the ones its own processes launch included.",
            "Chaque processus que lance cette conversation est signalé à son départ et à sa fin, y compris ceux que lancent ses propres processus.",
        ),
    ),
    (
        "port-failed",
        Text(
            "Every process this conversation launches is grouped, but their starts and ends are checked every half second: a very short one can be missed.",
            "Chaque processus que lance cette conversation est regroupé, mais leurs départs et leurs fins sont vérifiés toutes les demi-secondes : un processus très court peut échapper.",
        ),
    ),
    (
        "jobs-unavailable",
        Text(
            "Windows could not group the processes here: only the ones the conversation launches directly are seen, and a very short one can be missed.",
            "Windows n'a pas pu regrouper les processus ici : seuls ceux que la conversation lance directement sont vus, et un processus très court peut échapper.",
        ),
    ),
    (
        "children",
        Text(
            "On this system only the programs the conversation starts itself are listed, not the programs those start.",
            "Sur ce système, seuls les programmes que la conversation lance elle-même sont listés, pas ceux que ces programmes lancent à leur tour.",
        ),
    ),
];
const RUNS: Text = Text("{} runs", "{} lancements");
const RUNS_TIP: Text = Text(
    "The same command ended the same way {} times; the last run is shown.",
    "La même commande a fini de la même façon {} fois ; le dernier lancement est affiché.",
);
const EXIT: Text = Text("Exit", "Sortie");
const PARENT: Text = Text("Parent PID", "PID parent");
const CPU_TIME: Text = Text("CPU time", "Temps CPU");
const DISK: Text = Text("I/O", "E/S");
const PEAK: Text = Text("Peak memory", "Mémoire maximale");
/// The name of the line that says how the programs are followed: no program has it.
const TRACKING: &str = "//tracking";
/// Where what is under a row begins, and how far it stays from the right side.
const INSET: f32 = 50.0;
const END: f32 = 14.0;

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
            running.sort_by_key(|one| std::cmp::Reverse(one.started_at.0));
            over.sort_by_key(|one| std::cmp::Reverse(one.started_at.0));
            let running: Vec<_> = running.into_iter().map(|one| (one, 1)).collect();
            for (name, count, runs) in
                [(words.say(AT_WORK), running.len(), running), (words.say(NO_LONGER), over.len(), folded(&over))]
            {
                if count > 0 && rows.section(name, count) {
                    runs.into_iter().for_each(|(one, runs)| process(rows, view, one, runs));
                }
            }
            tracking(rows, view);
        });
    }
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

/// What this machine can see of the programs.
fn tracking(rows: &mut Rows, view: &View) {
    let (words, how) = (view.set.words, &view.store.tracking);
    // A core of before the reasons says only whether it is told of each program.
    let told = how["mode"] == "events";
    let reason = how["reason"].as_str().unwrap_or(if told { "jobs" } else { "children" });
    let Some((_, reason)) = REASONS.iter().find(|(name, _)| *name == reason) else { return };
    let open = rows.is_flipped(TRACKING);
    rows.row(Row {
        key: TRACKING.into(),
        heads: Some(open),
        title: words.say(if told { ALL_TRACKED } else { LIMITED }).into(),
        order: Some(Order::Panel(Wish::Flip(TRACKING.into()))),
        quiet: true,
        ..Row::default()
    });
    if open {
        rows.none(words.say(*reason));
    }
}

fn process(rows: &mut Rows, view: &View, one: &ProcessRecord, runs: usize) {
    let words = view.set.words;
    let key = format!("{}:{}", one.pid, one.started_at.0);
    let open = rows.is_flipped(&key);
    let failed = one.exit_code.filter(|code| *code != 0);
    let took = one.exited_at.map(|at| words.lasted((at.0 - one.started_at.0) as f32 / 1000.0));
    let line = one.command_line.clone().unwrap_or_else(|| one.exe.clone());
    let code = failed.map(|code| format!("{} {code}", words.say(EXIT)));
    let memory = one.peak_memory_bytes.map(|bytes| words.weight(bytes));
    let cpu = one.cpu_ms.map(|spent| format!("CPU {}", words.lasted(spent as f32 / 1000.0)));
    // How long it lasted and what it took are why a person opens this.
    let count = (runs > 1).then(|| words.fill(RUNS, runs.to_string()));
    let used = [count, memory, cpu].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let again = if runs > 1 { format!("\n{}", words.fill(RUNS_TIP, runs.to_string())) } else { String::new() };
    rows.row(Row {
        key: key.clone(),
        heads: Some(open),
        title: super::files::split(&one.exe).0.into(),
        after: used,
        under: if open { String::new() } else { line.clone() },
        state: failed.map(|_| State::Failed),
        end: [code, took].into_iter().flatten().collect::<Vec<_>>().join(", "),
        since: one.exited_at.is_none().then_some(one.started_at),
        order: Some(Order::Panel(Wish::Flip(key))),
        tip: format!("{line}{again}"),
        ..Row::default()
    });
    if open {
        rows.sheet(details(rows, one, line));
    }
}

/// All that is known of one, with its whole command.
fn details(rows: &Rows, one: &ProcessRecord, line: String) -> Sheet {
    let (set, words, theme) = (rows.set, rows.set.words, rows.set.theme);
    let facts = [
        ("PID", Some(one.pid.to_string())),
        (words.say(PARENT), one.parent_pid.map(|pid| pid.to_string())),
        (words.say(CPU_TIME), one.cpu_ms.map(|spent| words.lasted(spent as f32 / 1000.0))),
        (words.say(DISK), one.io_bytes.map(|bytes| words.weight(bytes))),
        (words.say(PEAK), one.peak_memory_bytes.map(|bytes| words.weight(bytes))),
    ];
    let mut sheet = Sheet::default();
    let wide = rows.wide - INSET - END;
    // What the system did not tell is left out.
    let known = facts.into_iter().filter_map(|(name, fact)| Some((name, fact?)));
    let mut top = 4.0;
    for (nth, (name, fact)) in known.enumerate() {
        let left = INSET + (nth % 2) as f32 * wide / 2.0;
        top = 4.0 + (nth / 2) as f32 * 38.0;
        sheet.text(pos2(left, top), meta(set, name, theme.muted));
        sheet.text(pos2(left, top + 16.0), meta(set, fact, theme.foreground));
    }
    let said = set.text(line, Theme::text(Face::Mono, CODE, theme.foreground), wide - 20.0);
    let card = Rect::from_min_size(pos2(INSET, top + 42.0), vec2(wide, said.size().y + 16.0));
    sheet.fill(card, RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
    sheet.text(card.min + vec2(10.0, 8.0), said);
    let mut bottom = card.bottom();
    // A bare name has no path to add.
    if one.command_line.is_some() && super::files::split(&one.exe).0 != one.exe {
        let path = set.text(&*one.exe, Theme::text(Face::Mono, TEXT_META, theme.muted), wide);
        let tall = path.size().y;
        sheet.text(pos2(INSET, bottom + 6.0), path);
        bottom += 6.0 + tall;
    }
    sheet.size.y = bottom + 10.0;
    sheet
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
