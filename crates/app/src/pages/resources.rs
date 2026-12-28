//! What the agents may hold of the memory of the machine, what they hold, and each program they run.

use super::{others::learned, table::value};
use crate::{
    app::{Order, Shown, View},
    form::{Form, hand, keep},
    live,
    order::{self, State},
    sheet::{Look, press},
    state,
    store::Store,
    texts::{AGENTS, CANCEL, DURATION, MEGA, MEMORY, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
    times::elapsed,
    tip,
    toasts::memory::{reached, what},
    words::Words,
};
use api::{
    Empty, ThreadId, Time,
    resources::{List, Machine, MachineSnapshot, Memory, MemoryState, ProcessRecord, ThreadResources},
    threads::ThreadParams,
    trace::{KeepAwake, MemoryNews},
};
use egui::{Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, WidgetInfo, accesskit::Role, pos2, vec2};
use std::cmp::Reverse;

const MB: u64 = 1024 * 1024;

const AUTO: Text = Text("Auto: {}", "Auto\u{a0}: {}");
const CAPPED: Text = Text(
    "Applies as {}: one conversation never takes more than the budget for all agents.",
    "S'applique comme {}\u{a0}: une conversation ne prend jamais plus que le budget de tous les agents.",
);
const ABOVE: Text = Text(
    "More than the memory free now ({}): the limit counts as crossed until that much is free.",
    "Plus que la mémoire libre en ce moment ({})\u{a0}: la limite compte comme dépassée tant qu'il n'y en a pas autant de libre.",
);
const LAST: Text = Text("Last stop in this conversation: {}", "Dernier arrêt dans cette conversation\u{a0}: {}");
const SLEEPS: Text = Text(
    "This machine has no sleep inhibitor Boite can hold, so it may still sleep.",
    "Cette machine n'a aucun inhibiteur de veille que Boite puisse tenir\u{a0}: elle peut encore se mettre en veille.",
);
const WHOLE: Text = Text("Memory of this machine: {}", "Mémoire de cette machine\u{a0}: {}");
const CEILING: Text = Text("Agent ceiling", "Plafond des agents");
const ONE: Text = Text("One conversation", "Une conversation");
const FREE: Text = Text("Kept free", "Gardé libre");
const BAR: Text = Text(
    "The ceiling is the most memory all agents may hold together, one conversation at most its own limit. The reserve is memory left free for the rest of the machine: below it, Boite steps in.",
    "Le plafond est le maximum de mémoire que tous les agents peuvent occuper ensemble, une conversation au plus sa propre limite. La réserve est la mémoire laissée libre pour le reste de la machine\u{a0}: en dessous, Boite intervient.",
);
const OF_BUDGET: Text = Text("Agents / budget", "Agents / budget");
const AVAILABLE: Text = Text("Available / reserve", "Disponible / réserve");
const AVAILABLE_ONLY: Text = Text("Available", "Disponible");
pub const UNKNOWN: Text = Text("Not available", "Indisponible");
const PROTECTION: Text = Text("Protection status", "État de la protection");
const ENOUGH: Text = Text("Enough memory", "Mémoire suffisante");
const CROSSED: Text = Text("Memory limit crossed", "Limite de mémoire dépassée");
const OFF: Text = Text("Memory protection is off", "Protection mémoire désactivée");
pub const IDLE: Text = Text("Nothing is running right now.", "Rien ne tourne en ce moment.");
pub const PROCESSES: Text = Text("processes", "processus");
const KILL: Text = Text("Kill tree", "Tuer l'arborescence");
const ASKS: Text =
    Text("Kill every process of this conversation?", "Tuer tous les processus de cette conversation\u{a0}?");
const KILLS: Text = Text("Kill", "Tuer");
const EXECUTABLE: Text = Text("Executable", "Exécutable");
const PID: Text = Text("PID", "PID");
/// The head of a table of programs, each of its rows, and where the column of their numbers ends.
const HEAD: f32 = 52.0;
const ROW: f32 = 33.0;
const PIDS: f32 = 0.68;
/// Between two numbers side by side, and the least that one takes.
const APART: f32 = 32.0;
const LEAST: f32 = 160.0;

/// What the settings come to on this machine, in megabytes, as the core counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Limits {
    total: u64,
    budget: u64,
    cap: u64,
    reserve: u64,
}

impl Limits {
    fn of(total: u64, [percent, cap, reserve]: [u64; 3]) -> Self {
        let or = |chosen: u64, usual: u64| if chosen > 0 { chosen } else { usual };
        let budget = total * percent / 100;
        let least = (total / 10).max((total / 4).min(3072));
        Self { total, budget, cap: or(cap, budget / 2).min(budget), reserve: or(reserve, least) }
    }

    /// None while the protection is off, or the machine is not known.
    fn now(view: &View) -> Option<Self> {
        if !is_on(view) {
            return None;
        }
        let machine = view.store.facts.known::<Machine>()?;
        Some(Self::of(machine.memory.total_bytes / MB, KEYS.map(|key| chosen(view, key))))
    }
}

const KEYS: [&str; 3] = ["agentMemoryBudgetPercent", "threadMemoryCapMb", "memoryReserveMb"];

fn chosen(view: &View, key: &str) -> u64 {
    value(view, key).as_u64().unwrap_or_default()
}

fn is_on(view: &View) -> bool {
    value(view, "memoryProtection").as_bool().unwrap_or(true)
}

fn mega(words: &Words, mb: u64) -> String {
    words.fill(MEGA, words.grouped(mb))
}

/// Under the switch: what was stopped last in the conversation that is open, by the limit to raise.
pub fn last(form: &mut Form) {
    let (words, view) = (form.view.set.words, form.view);
    let event = view.store.open.as_ref().and_then(|open| open.stopped.as_ref()).filter(|_| is_on(&view));
    let Some((event, MemoryNews::Killed { reason, limit_bytes })) = event.map(|event| (event, event.what)) else {
        return;
    };
    let what = Some(what(words, event)).filter(|what| !what.is_empty());
    let what = what.unwrap_or_else(|| words.say(UNKNOWN).into());
    let said = format!("{}. {}", words.fill(LAST, what), reached(words, reason, limit_bytes));
    form.remark(&said, view.set.theme.muted);
}

/// Why this machine cannot be kept awake, when nothing here can.
pub fn sleeps(view: &View) -> Option<Text> {
    view.store.facts.known::<KeepAwake>().filter(|vigil| !vigil.available).map(|_| SLEEPS)
}

/// What is said under one of the limits: what it is here when nothing chose it, or why less than it applies.
pub fn note(view: &View, key: &str) -> Option<String> {
    let (words, limits, now) = (view.set.words, Limits::now(view)?, chosen(view, key));
    let auto = |mb| Some(words.fill(AUTO, mega(words, mb)));
    match KEYS.iter().position(|one| *one == key)? {
        0 => Some(mega(words, limits.budget)),
        1 if now == 0 => auto(limits.cap),
        1 if now > limits.budget => Some(words.fill(CAPPED, mega(words, limits.budget))),
        2 if now == 0 => auto(limits.reserve),
        2 => {
            let free = view.store.facts.known::<Machine>()?.memory.available_bytes?;
            (now * MB > free).then(|| words.fill(ABOVE, words.weight(free)))
        }
        _ => None,
    }
}

/// What is said in the field of the most of one conversation while nothing chose it: a zero there would read as none.
pub fn usual(view: &View, key: &str) -> Option<String> {
    (key == KEYS[1] && chosen(view, key) == 0).then(|| note(view, key).unwrap_or_default())
}

/// How much memory one of the limits is here.
pub fn comes_to(view: &View, key: &str) -> Option<String> {
    let limits = Limits::now(view)?;
    let nth = KEYS.iter().position(|one| *one == key)?;
    Some(view.set.words.weight([limits.budget, limits.cap, limits.reserve][nth] * MB))
}

/// The memory of the machine: what the agents may hold from its start, what one may as a mark in it, and what stays
/// free from its end.
pub fn bar(form: &mut Form) {
    let Some(limits) = Limits::now(&form.view) else { return };
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let size = |mb: u64| words.weight(mb * MB);
    let whole = words.fill(WHOLE, size(limits.total));
    let keys = [(CEILING, limits.budget), (ONE, limits.cap), (FREE, limits.reserve)];
    let said = keys.map(|(name, mb)| format!("{} {}", words.say(name), size(mb)));
    let track = form.more(30.0);
    let track = Rect::from_center_size(track.center(), vec2(track.width(), 10.0));
    let read = form.ui.interact(track, form.ui.scope_id().with("limits"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("{whole}. {}", said.join(", "))));
    let part = |mb: u64| track.width() * (mb as f32 / limits.total.max(1) as f32).min(1.0);
    let painter = form.ui.painter().with_clip_rect(track.intersect(form.ui.clip_rect()));
    painter.rect_filled(track, RADIUS_SM, theme.surface_3);
    painter.rect_filled(track.with_max_x(track.left() + part(limits.budget)), RADIUS_SM, theme.accent);
    let mark = Rect::from_center_size(pos2(track.left() + part(limits.cap), track.center().y), vec2(2.0, 10.0));
    painter.rect_filled(mark, 0, theme.background);
    hatch(&painter, track.with_min_x(track.right() - part(limits.reserve)), theme.muted);
    // The names under it, on as many lines as they need.
    let mut left = track.left();
    let mut line = form.more(24.0);
    for (nth, ((name, mb), said)) in keys.into_iter().zip(said).enumerate() {
        let name = set.line(words.say(name), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let value = set.line(size(mb), Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
        let wide = 16.0 + name.size().x + 5.0 + value.size().x;
        if left > line.left() && left + wide > line.right() {
            (line, left) = (form.more(24.0), track.left());
        }
        let key = Rect::from_center_size(pos2(left + 5.0, line.center().y), vec2(10.0, 10.0));
        match nth {
            0 => drop(form.ui.painter().rect_filled(key, 3, theme.accent)),
            1 => drop(form.ui.painter().rect_filled(key.shrink2(vec2(4.0, 0.0)), 0, theme.foreground)),
            _ => hatch(&form.ui.painter().with_clip_rect(key), key, theme.muted),
        }
        let place = Rect::from_min_size(pos2(left, line.top()), vec2(wide, line.height()));
        let read = form.ui.interact(place, form.ui.scope_id().with(("key", nth)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        let at = pos2(left + 16.0, line.center().y - name.size().y / 2.0);
        form.ui.painter().galley(at + vec2(name.size().x + 5.0, 0.0), value, theme.foreground);
        form.ui.painter().galley(at, name, theme.muted);
        left += wide + 18.0;
    }
    let whole = set.line(whole, Theme::text(Face::Text, TEXT_META, theme.muted), track.width());
    if left + whole.size().x + tip::ROOM > line.right() {
        line = form.more(24.0);
    }
    let at = pos2((line.right() - whole.size().x - tip::ROOM).max(line.left()), line.center().y);
    let wide = whole.size();
    form.read(at - vec2(0.0, wide.y / 2.0), whole, theme.muted);
    tip::show(form.ui, set, at + vec2(wide.x, 0.0), words.say(MEMORY), &[("", words.say(BAR))]);
    form.more(8.0);
}

/// Thin lines across a place, for what nobody fills.
fn hatch(painter: &egui::Painter, place: Rect, ink: Color32) {
    let mut left = place.left() - place.height();
    while left < place.right() {
        let ends = [pos2(left, place.bottom()), pos2(left + place.height(), place.top())];
        painter.with_clip_rect(place.intersect(painter.clip_rect())).line_segment(ends, Stroke::new(1.5, ink));
        left += 4.0;
    }
}

/// How near the limits are.
pub fn now(form: &mut Form) {
    live::look::<Machine>(form, Empty {}, None);
    live::look::<Memory>(form, Empty {}, None);
    learned::<Machine>(form, MEMORY, memory);
}

/// What the agents run, each on a card of its own.
pub fn show(form: &mut Form) {
    live::look::<List>(form, Empty {}, None);
    let theme = form.view.set.theme;
    let all = match form.view.store.facts.of::<List>() {
        None => return form.bare(|form| form.wait()),
        Some(Err(reason)) => return form.bare(|form| form.note(reason, theme.danger)),
        Some(Ok(all)) => all,
    };
    let mut all: Vec<_> = all.iter().filter(|one| !one.live.is_empty() || one.load.processes > 0).collect();
    if all.is_empty() {
        return form.bare(|form| form.note(form.view.set.words.say(IDLE), theme.muted));
    }
    all.sort_by_key(|one| Reverse(one.load.memory_bytes));
    let id = Id::unique("kills");
    let mut asked: Option<ThreadId> = hand(form.ui.ctx(), form.view.store, id);
    live::rows(
        form,
        Id::unique("running"),
        &mut all,
        |one| one.thread_id,
        |form, one| {
            form.part(one.thread_id, true, |form| {
                form.cells(1, (f32::INFINITY, 1, true), |form, _| running(form, one, &mut asked));
                form.ui.add_space(20.0);
            });
        },
    );
    keep(form.ui.ctx(), form.view.store, id, asked);
}

/// Three numbers side by side, each under its name.
fn memory(form: &mut Form, machine: &MachineSnapshot) {
    let (view, set, words, theme) = (form.view, form.view.set, form.view.set.words, form.view.set.theme);
    let limits = Limits::now(&view);
    let over = |bytes: Option<u64>, limit: Option<u64>| {
        let bytes = bytes.map_or_else(|| words.say(UNKNOWN).into(), |bytes| words.weight(bytes));
        limit.map_or_else(|| bytes.clone(), |mb| format!("{bytes} / {}", words.weight(mb * MB)))
    };
    let (agents, free) = if is_on(&view) { (OF_BUDGET, AVAILABLE) } else { (AGENTS, AVAILABLE_ONLY) };
    let (said, ink) = match view.store.facts.known::<Memory>().map(|memory| memory.state) {
        _ if !is_on(&view) => (OFF, theme.foreground),
        Some(MemoryState::Ok) => (ENOUGH, theme.foreground),
        Some(MemoryState::Critical) => (CROSSED, theme.danger),
        None => (UNKNOWN, theme.foreground),
    };
    let numbers = [
        (agents, over(Some(machine.memory.agent_bytes), limits.map(|limits| limits.budget)), theme.foreground),
        (free, over(machine.memory.available_bytes, limits.map(|limits| limits.reserve)), theme.foreground),
        (PROTECTION, words.say(said).into(), ink),
    ];
    let across = (((form.wide() + APART) / (LEAST + APART)) as usize).clamp(1, numbers.len());
    let wide = (form.wide() - APART * (across - 1) as f32) / across as f32;
    for (nth, row) in numbers.chunks(across).enumerate() {
        let place = if nth == 0 { form.room(70.0) } else { form.more(60.0) };
        for (nth, (name, value, ink)) in row.iter().enumerate() {
            let left = place.left() + (wide + APART) * nth as f32;
            let name = set.line(words.say(*name), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
            let value = set.line(&**value, Theme::text(Face::Text, TEXT_META, *ink), wide);
            let top = place.center().y - (name.size().y + value.size().y + 6.0) / 2.0;
            let below = top + name.size().y + 6.0;
            form.read(pos2(left, top), name, theme.muted);
            form.read(pos2(left, below), value, *ink);
        }
    }
}

/// One conversation: how it stands and what it holds, then a table of its programs.
fn running(form: &mut Form, one: &ThreadResources, asked: &mut Option<ThreadId>) {
    let (view, set, words, theme) = (form.view, form.view.set, form.view.set.words, form.view.set.theme);
    let (all, tall) = (form.ui.available_width(), HEAD + ROW * (one.live.len() + 1) as f32);
    let place = form.ui.allocate_exact_size(vec2(all, tall), Sense::hover()).0;
    if !form.is_near(place) {
        return;
    }
    let head = place.with_max_y(place.top() + HEAD);
    let round = CornerRadius { nw: RADIUS_LG, ne: RADIUS_LG, sw: 0, se: 0 };
    form.ui.painter().rect_filled(head, round, theme.surface_2);
    form.ui.painter().hline(place.x_range(), head.bottom(), Theme::hairline(theme.border));
    let (middle, mut right) = (head.center().y, head.right() - 10.0);
    if *asked == Some(one.thread_id) {
        if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
            *asked = None;
        }
        right -= 4.0;
        if form.end_red(&mut right, middle, words.say(KILLS)).clicked() {
            form.orders.push(Order::change::<api::resources::KillTree>(ThreadParams { thread_id: one.thread_id }));
            *asked = None;
        }
        form.end_words(&mut right, middle, (None, words.say(ASKS)), theme.danger);
    } else if form.end_red(&mut right, middle, words.say(KILL)).clicked() {
        *asked = Some(one.thread_id);
    }
    let load = [
        format!("{} {}", one.load.processes, words.say(PROCESSES)),
        if one.load_available.cpu { cpu(words, one.load.cpu_percent) } else { words.say(UNKNOWN).into() },
        if one.load_available.memory { words.weight(one.load.memory_bytes) } else { words.say(UNKNOWN).into() },
    ];
    for said in load.iter().rev() {
        form.end_words(&mut right, middle, (None, said), theme.muted);
    }
    stands(form, view.store, one, pos2(head.left() + 18.0, middle));
    let ground = Rect::from_min_max(pos2(head.left() + 30.0, middle - 14.0), pos2(right, middle + 14.0));
    let title = set.line(&*one.title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), ground.width());
    let ground = ground.with_max_x(ground.left() + title.size().x);
    if press(form.ui, form.ui.scope_id().with("open"), ground, &one.title, Look::Drawn, theme).clicked() {
        form.orders.push(Order::Show(Shown::Thread(one.thread_id)));
    }
    form.ui.painter().galley(ground.left_center() - vec2(0.0, title.size().y / 2.0), title, theme.foreground);
    let names = [EXECUTABLE, PID, DURATION].map(|name| words.say(name).to_string());
    let row = Rect::from_min_size(head.left_bottom(), vec2(place.width(), ROW));
    cells(form, row, &names, Face::Medium);
    for (nth, process) in one.live.iter().enumerate() {
        let row = row.translate(vec2(0.0, ROW * (nth + 1) as f32));
        form.ui.painter().hline(row.x_range(), row.top(), Theme::hairline(theme.border));
        program(form, process, row.with_min_y(row.top() + 1.0));
    }
}

/// The three words of a row of the table: the first from its start, the others up to where their column ends.
fn cells(form: &Form, row: Rect, said: &[String; 3], face: Face) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let row = row.shrink2(vec2(10.0, 0.0));
    let ends = [None, Some(row.left() + row.width() * PIDS), Some(row.right())];
    for (nth, (said, end)) in said.iter().zip(ends).enumerate() {
        let face = if nth == 0 && face == Face::Text { Face::Mono } else { face };
        let wide = row.width() * if nth == 0 { PIDS - 0.15 } else { 0.3 };
        let said = set.line(&**said, Theme::text(face, TEXT_META, theme.foreground), wide);
        let left = end.map_or(row.left(), |end| end - said.size().x);
        form.ui.painter().galley(pos2(left, row.center().y - said.size().y / 2.0), said, theme.foreground);
    }
}

fn stands(form: &Form, store: &Store, one: &ThreadResources, at: Pos2) {
    let set = form.view.set;
    match store.thread(one.thread_id).map(|thread| order::state(thread).0) {
        // The page is looked at for a while: nothing turns in it.
        Some(State::Works) => {
            form.ui.painter().circle_filled(at, 4.0, set.theme.accent_text);
        }
        Some(state) => state::mark(form.ui, set, state, at),
        None => {}
    }
}

/// How busy the processors are. A little is not nothing.
pub fn cpu(words: &Words, percent: f32) -> String {
    let digits = usize::from((0.05..9.95).contains(&percent));
    let said = format!("{percent:.digits$}");
    if words.french { format!("{}\u{a0}%", said.replace('.', ",")) } else { format!("{said}%") }
}

/// A program by its name, its number and how long it has run. The command that began it is under the pointer.
fn program(form: &Form, one: &ProcessRecord, row: Rect) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let (name, command) = (crate::runs::file(&one.exe), one.command_line.as_ref().unwrap_or(&one.exe));
    let since = elapsed(words, one.started_at, Time::now());
    let read = form.ui.interact(row, form.ui.scope_id().with(("process", one.pid)), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}, PID {}, {since}, {command}", one.pid)));
    if read.hovered() {
        form.ui.painter().rect_filled(row, 0, theme.surface_2);
    }
    cells(form, row, &[name.into(), one.pid.to_string(), since], Face::Text);
    read.on_hover_text(command);
}

#[cfg(test)]
mod tests {
    use super::{Limits, cpu};
    use crate::words::Words;

    #[test]
    fn a_little_is_not_nothing() {
        let of = |percent| cpu(Words::of("en"), percent);
        assert_eq!([of(0.0), of(0.4), of(9.96), of(42.4)], ["0%", "0.4%", "10%", "42%"]);
        assert_eq!(cpu(Words::of("fr"), 0.4), "0,4\u{a0}%");
    }

    /// The same numbers as the core comes to, in `memory.rs`.
    #[test]
    fn the_limits_are_those_of_the_core() {
        let of = |total, chosen| {
            let Limits { budget, cap, reserve, .. } = Limits::of(total, chosen);
            (budget, cap, reserve)
        };
        assert_eq!(of(64_000, [60, 0, 0]), (38_400, 19_200, 6400));
        assert_eq!(of(8000, [50, 0, 0]), (4000, 2000, 2000));
        assert_eq!(of(8000, [50, 6000, 512]), (4000, 4000, 512));
    }
}
