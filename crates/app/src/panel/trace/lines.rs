//! What each program says in the panel: its name and how it stands, how long it lasted and what it took, its command.

use crate::{
    app::{Order, View},
    diff::CODE,
    panel::{Wish, files::split, page::Rows},
    sheet::{Look, Sheet, meta},
    texts::{DURATION, FAILED, MACHINE, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{Time, builds::Run, resources::ProcessRecord, threads::Load};
use egui::{Align2, Color32, Rect, pos2, vec2};

const NO_PROCESSES: Text =
    Text("This conversation has launched no process yet.", "Cette conversation n'a lancé aucun processus.");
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
const RECORDED: [Text; 2] = [Text("{} recorded", "{} enregistré"), Text("{} recorded", "{} enregistrés")];
const ACTIVE: [Text; 2] = [Text("{} active", "{} actif"), Text("{} active", "{} actifs")];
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
const MEMORY_NOW: Text = Text("Memory now", "Mémoire actuelle");
const LIVE: Text = Text("live", "en cours");
const FINISHED: Text = Text("Finished", "Terminé");
const WAITS: Text = Text("queued", "en attente");
const UNKNOWN: Text = Text("Unknown", "Inconnu");
/// The name of the line that says how the programs are followed: no program has it.
const TRACKING: &str = "//tracking";
/// Where the names begin, after what opens them, and how far all stays from the right side.
const INSET: f32 = 33.0;
const END: f32 = 12.0;
/// From one line of a program to the next.
const LINE: f32 = 25.0;

/// How many there are, and what they take of the machine now.
pub fn load(rows: &mut Rows, view: &View, (all, goes_on): (usize, usize), load: Option<Load>) {
    let words = view.set.words;
    let count = |many: usize, said: [Text; 2]| words.fill(said[usize::from(many > 1)], many);
    let mut facts = vec![(format!("{} · {}", count(all, RECORDED), count(goes_on, ACTIVE)), String::new())];
    if let Some(load) = load {
        // A Mac says nothing of a conversation's own processors: its 0 is not one.
        let used = if view.store.os == "macos" {
            words.say(UNKNOWN).into()
        } else {
            words.percent(f64::from(load.cpu_percent) / 100.0)
        };
        facts.push(("CPU".into(), used));
        facts.push((words.say(MEMORY_NOW).into(), words.weight(load.memory_bytes)));
    }
    let mut sheet = Sheet::default();
    let middle = said(rows, &mut sheet, (12.0, 19.0), facts);
    sheet.size.y = middle + 17.0;
    rows.sheet(sheet);
}

/// What this machine can see of the programs.
pub fn tracking(rows: &mut Rows, view: &View) {
    let (set, theme, words, how) = (rows.set, rows.set.theme, rows.set.words, &view.store.tracking);
    // A core of before the reasons says only whether it is told of each program.
    let told = how["mode"] == "events";
    let reason = how["reason"].as_str().unwrap_or(if told { "jobs" } else { "children" });
    let Some((_, reason)) = REASONS.iter().find(|(name, _)| *name == reason) else { return };
    let open = rows.is_flipped(TRACKING);
    let name = words.say(if told { ALL_TRACKED } else { LIMITED });
    let mut sheet = Sheet::default();
    let ink = if open { theme.foreground } else { theme.muted };
    let line = meta(set, name, ink);
    let ground = Rect::from_min_size(pos2(8.0, 9.0), vec2(line.size().x + INSET, 26.0));
    sheet.press(ground, name, Look::Drawn, Order::Panel(Wish::Flip(TRACKING.into())));
    chevron(rows, &mut sheet, open, 22.0, ink);
    sheet.mark(Align2::LEFT_CENTER, pos2(INSET, 22.0), line);
    let mut bottom = 35.0;
    if open {
        let format = Theme::text(Face::Text, TEXT_BODY, theme.muted);
        let why = set.text(words.say(*reason), format, rows.wide - INSET - END);
        bottom += 6.0 + why.size().y;
        sheet.text(pos2(INSET, 41.0), why);
    }
    sheet.size.y = bottom + 12.0;
    rows.pressed(TRACKING, sheet);
}

/// In place of the programs when there is none.
pub fn nothing(rows: &mut Rows) {
    rows.none(rows.set.words.say(NO_PROCESSES));
}

/// One program, or the last of those that ran the same command and ended the same way.
pub fn process(rows: &mut Rows, one: &ProcessRecord, runs: usize, now: Time) {
    let (words, theme) = (rows.set.words, rows.set.theme);
    let line = one.command_line.clone().unwrap_or_else(|| one.exe.clone());
    let (state, ink) = match (one.exited_at, one.exit_code) {
        (None, _) => (words.say(LIVE).to_owned(), theme.foreground),
        (_, Some(0)) => (words.say(FINISHED).into(), theme.muted),
        (_, None) => (words.say(UNKNOWN).into(), theme.muted),
        (_, Some(code)) => (format!("{} {code}", words.say(EXIT)), theme.danger),
    };
    let mut facts =
        vec![(words.say(DURATION).to_owned(), spent(rows, one.exited_at.unwrap_or(now).0 - one.started_at.0))];
    // A peak the system could not tell is left out.
    facts.extend(one.peak_memory_bytes.map(|bytes| (words.say(PEAK).into(), words.weight(bytes))));
    let path = split(&one.exe).0;
    let head = Head {
        key: format!("{}:{}", one.pid, one.started_at.0),
        name: path.into(),
        again: if runs > 1 { runs } else { 0 },
        state: (state, ink),
        facts,
        line: line.clone(),
        tip: format!("{}\npid {}", one.exe, one.pid),
    };
    head.show(rows, |rows, sheet, top| {
        let facts = [
            ("PID", one.pid.to_string()),
            (words.say(PARENT), one.parent_pid.map_or_else(|| words.say(UNKNOWN).into(), |pid| pid.to_string())),
            (words.say(CPU_TIME), one.cpu_ms.map_or_else(|| "-".into(), |took| spent(rows, took as i64))),
            (words.say(DISK), one.io_bytes.map_or_else(|| "-".into(), |bytes| words.weight(bytes))),
        ];
        let half = (rows.wide - INSET - END + 8.0) / 2.0;
        for (nth, (name, fact)) in facts.into_iter().enumerate() {
            let at = pos2(INSET + (nth % 2) as f32 * half, top + (nth / 2) as f32 * 50.0);
            sheet.text(at, meta(rows.set, name, theme.muted));
            sheet.text(at + vec2(0.0, 22.0), meta(rows.set, fact, theme.foreground));
        }
        // A bare name has no path to add.
        let is_path = one.command_line.is_some() && path != one.exe;
        whole(rows, sheet, top + 102.0, &line, if is_path { &one.exe } else { "" });
    });
}

/// A command that the machines of the group share out.
pub fn build(rows: &mut Rows, run: &Run, now: Time) {
    let (words, theme) = (rows.set.words, rows.set.theme);
    let (state, ink) = match &*run.state {
        "waits" => (words.say(WAITS).to_owned(), theme.foreground),
        "runs" => (words.say(LIVE).into(), theme.foreground),
        "ok" => (words.say(FINISHED).into(), theme.muted),
        other => (
            other
                .strip_prefix("exit ")
                .map_or_else(|| words.say(FAILED).into(), |code| format!("{} {code}", words.say(EXIT))),
            theme.danger,
        ),
    };
    let from = run.began.unwrap_or(run.asked) as i64 * 1000;
    let took = run.secs.map_or(now.0 - from, |secs| (secs * 1000.0) as i64);
    let mut facts: Vec<_> = run.machine.iter().map(|name| (words.say(MACHINE).to_owned(), name.clone())).collect();
    facts.push((words.say(DURATION).into(), spent(rows, took)));
    facts.extend(run.cpu.map(|secs| (words.say(CPU_TIME).into(), spent(rows, (secs * 1000.0) as i64))));
    let head = Head {
        key: format!("//build:{}", run.run),
        name: run.cmd.clone(),
        again: 0,
        state: (state, ink),
        facts,
        line: if run.state == "waits" { run.note.clone() } else { String::new() },
        tip: run.cmd.clone(),
    };
    head.show(rows, |rows, sheet, top| whole(rows, sheet, top, &run.cmd, &run.note));
}

/// What is said of one before it is opened.
struct Head {
    key: String,
    name: String,
    /// How many times it ran, when that is more than once.
    again: usize,
    state: (String, Color32),
    facts: Vec<(String, String)>,
    /// Its command, on one line while it is closed.
    line: String,
    tip: String,
}

impl Head {
    fn show(self, rows: &mut Rows, inside: impl FnOnce(&Rows, &mut Sheet, f32)) {
        let (set, theme, words) = (rows.set, rows.set.theme, rows.set.words);
        let (open, right) = (rows.is_flipped(&self.key), rows.wide - END);
        let mut sheet = Sheet::default();
        let name = [&*self.name, &self.state.0, &self.line].into_iter().filter(|said| !said.is_empty());
        let name = name.collect::<Vec<_>>().join(", ");
        let ground = Rect::from_min_max(pos2(END, 6.0), pos2(right, 70.0));
        sheet.press(ground, name, Look::Drawn, Order::Panel(Wish::Flip(self.key.clone())));
        let mut tip = self.tip;
        chevron(rows, &mut sheet, open, 23.0, theme.muted);
        let state = meta(set, self.state.0, self.state.1);
        let mut end = right - state.size().x;
        sheet.mark(Align2::LEFT_CENTER, pos2(end, 23.0), state);
        if self.again > 0 {
            tip = format!("{tip}\n{}", words.fill(RUNS_TIP, self.again));
            let again = meta(set, words.fill(RUNS, self.again), theme.muted);
            end -= again.size().x + 7.0;
            sheet.mark(Align2::LEFT_CENTER, pos2(end, 23.0), again);
        }
        sheet.hint(&tip);
        let name = set.line(self.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), end - 7.0 - INSET);
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, 23.0), name);
        let mut middle = said(rows, &mut sheet, (INSET, 23.0 + LINE), self.facts);
        if open {
            inside(rows, &mut sheet, middle + 23.0);
        } else if !self.line.is_empty() {
            middle += LINE;
            let line = set.line(self.line, Theme::text(Face::Mono, TEXT_META, theme.muted), right - INSET);
            sheet.mark(Align2::LEFT_CENTER, pos2(INSET, middle), line);
        }
        let bottom = if open { sheet.size.y + 12.0 } else { middle + 22.0 };
        sheet.fill(
            Rect::from_min_size(pos2(END, bottom), vec2(right - END, 1.0)),
            0,
            theme.border,
            Color32::TRANSPARENT,
        );
        sheet.size.y = bottom + 1.0;
        rows.pressed(&self.key, sheet);
    }
}

/// Names, each with what it says after it, on as many lines as they need. Says where the last one is.
fn said(rows: &Rows, sheet: &mut Sheet, (left, mut middle): (f32, f32), facts: Vec<(String, String)>) -> f32 {
    let (theme, mut at) = (rows.set.theme, left);
    for (name, fact) in facts {
        let (name, fact) = (meta(rows.set, name, theme.muted), meta(rows.set, fact, theme.foreground));
        let after = name.size().x + if fact.is_empty() { 0.0 } else { 8.0 };
        let wide = after + fact.size().x;
        if at > left && at + wide > rows.wide - END {
            (at, middle) = (left, middle + LINE);
        }
        // A row has its own name, and takes the press over all of itself.
        if left < INSET {
            sheet.text(pos2(at, middle - name.size().y / 2.0), name);
        } else {
            sheet.mark(Align2::LEFT_CENTER, pos2(at, middle), name);
        }
        sheet.mark(Align2::LEFT_CENTER, pos2(at + after, middle), fact);
        at += wide + 16.0;
    }
    middle
}

/// All of a command, that a person can take, and what is said under it.
fn whole(rows: &Rows, sheet: &mut Sheet, top: f32, command: &str, under: &str) {
    let (set, theme, wide) = (rows.set, rows.set.theme, rows.wide - INSET - END);
    let command = set.text(command, Theme::text(Face::Mono, CODE, theme.foreground), wide - 16.0);
    let card = Rect::from_min_size(pos2(INSET, top), vec2(wide, command.size().y + 16.0));
    sheet.fill(card, RADIUS_SM, theme.background, Color32::TRANSPARENT);
    sheet.text(card.min + vec2(8.0, 8.0), command);
    if !under.is_empty() {
        let under = set.text(under, Theme::text(Face::Mono, TEXT_META, theme.muted), wide);
        sheet.text(pos2(INSET, card.bottom() + 6.0), under);
    }
}

fn chevron(rows: &Rows, sheet: &mut Sheet, open: bool, middle: f32, ink: Color32) {
    let mark = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    sheet.mark(Align2::CENTER_CENTER, pos2(19.0, middle), rows.set.icon(mark, 14.0, ink));
}

/// How long it took, down to the thousandth for what took less than a second.
fn spent(rows: &Rows, thousandths: i64) -> String {
    match thousandths.max(0) {
        few @ ..1000 => format!("{few}\u{a0}ms"),
        more => rows.set.words.lasted(more as f32 / 1000.0),
    }
}
