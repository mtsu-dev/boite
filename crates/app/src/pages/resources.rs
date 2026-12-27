//! What the agents may hold of the memory of the machine, what they hold, and each program they run.

use super::{others::learned, table::value};
use crate::{
    app::{Order, Shown, View},
    form::{Form, PAD, sure_button, sure_wide},
    live,
    order::{self, State},
    sheet::{Look, press},
    state,
    store::Store,
    texts::{AGENTS, MEGA, MEMORY, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
    times::elapsed,
    tip,
    toasts::memory::{reached, what},
    words::Words,
};
use api::{
    Empty, Time,
    resources::{List, Machine, MachineSnapshot, Memory, MemoryState, ProcessRecord, ThreadResources},
    threads::ThreadParams,
    trace::{KeepAwake, MemoryNews},
};
use egui::{Color32, Id, Rect, Sense, Stroke, WidgetInfo, accesskit::Role, pos2, vec2};
use std::cmp::Reverse;

const MB: u64 = 1024 * 1024;
const LINE: f32 = 46.0;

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
pub const LIVE: Text = Text("Running now", "En cours");
pub const IDLE: Text = Text("Nothing is running right now.", "Rien ne tourne en ce moment.");
pub const PROCESSES: Text = Text("processes", "processus");
const KILL: Text = Text("Kill tree", "Tuer l'arborescence");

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

/// Under the switch that keeps the machine awake: that nothing here can.
pub fn awake(form: &mut Form) {
    if form.view.store.facts.known::<KeepAwake>().is_some_and(|vigil| !vigil.available) {
        form.remark(form.view.set.words.say(SLEEPS), form.view.set.theme.muted);
    }
}

/// Under the share of all agents: how much that is here.
pub fn budget(form: &mut Form) {
    if let Some(limits) = Limits::now(&form.view) {
        form.remark(&mega(form.view.set.words, limits.budget), form.view.set.theme.muted);
    }
}

/// Under the most of one conversation: what nothing gives, or why it is less than what was written.
pub fn cap(form: &mut Form) {
    let (words, cap) = (form.view.set.words, chosen(&form.view, KEYS[1]));
    let said = match Limits::now(&form.view) {
        Some(limits) if cap == 0 => words.fill(AUTO, mega(words, limits.cap)),
        Some(limits) if cap > limits.budget => words.fill(CAPPED, mega(words, limits.budget)),
        _ => return,
    };
    form.remark(&said, form.view.set.theme.muted);
}

/// Under what stays free: what nothing gives, or that there is less now. Then all of them on one bar.
pub fn reserve(form: &mut Form) {
    let (words, reserve) = (form.view.set.words, chosen(&form.view, KEYS[2]));
    let Some(limits) = Limits::now(&form.view) else { return };
    let free = form.view.store.facts.known::<Machine>().and_then(|machine| machine.memory.available_bytes);
    if reserve == 0 {
        form.remark(&words.fill(AUTO, mega(words, limits.reserve)), form.view.set.theme.muted);
    } else if let Some(free) = free.filter(|free| reserve * MB > *free) {
        form.remark(&words.fill(ABOVE, words.weight(free)), form.view.set.theme.muted);
    }
    bar(form, limits);
}

/// The memory of the machine: what the agents may hold from its start, what one may as a mark in it, and what stays
/// free from its end.
fn bar(form: &mut Form, limits: Limits) {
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

/// How near the limits are, then what the agents run.
pub fn show(form: &mut Form) {
    live::look::<Machine>(form, Empty {}, None);
    live::look::<Memory>(form, Empty {}, None);
    live::look::<List>(form, Empty {}, None);
    learned::<Machine>(form, MEMORY, memory);
    learned::<List>(form, LIVE, |form, all| {
        if all.iter().all(|one| one.live.is_empty() && one.load.processes == 0) {
            form.note(form.view.set.words.say(IDLE), form.view.set.theme.muted);
        }
        let mut all: Vec<_> = all.iter().filter(|one| !one.live.is_empty() || one.load.processes > 0).collect();
        all.sort_by_key(|one| Reverse(one.load.memory_bytes));
        live::rows(
            form,
            Id::unique("running"),
            &mut all,
            |one| one.thread_id,
            |form, one| {
                form.part(one.thread_id, true, |form| running(form, one));
            },
        );
    });
}

fn memory(form: &mut Form, machine: &MachineSnapshot) {
    let (view, words, theme) = (form.view, form.view.set.words, form.view.set.theme);
    let limits = Limits::now(&view);
    let over = |bytes: Option<u64>, limit: Option<u64>| {
        let bytes = bytes.map_or_else(|| words.say(UNKNOWN).into(), |bytes| words.weight(bytes));
        limit.map_or_else(|| bytes.clone(), |mb| format!("{bytes} / {}", words.weight(mb * MB)))
    };
    let (agents, free) = if is_on(&view) { (OF_BUDGET, AVAILABLE) } else { (AGENTS, AVAILABLE_ONLY) };
    form.fact(words.say(agents), &over(Some(machine.memory.agent_bytes), limits.map(|limits| limits.budget)));
    form.fact(words.say(free), &over(machine.memory.available_bytes, limits.map(|limits| limits.reserve)));
    let (said, ink) = match view.store.facts.known::<Memory>().map(|memory| memory.state) {
        _ if !is_on(&view) => (OFF, theme.muted),
        Some(MemoryState::Ok) => (ENOUGH, theme.muted),
        Some(MemoryState::Critical) => (CROSSED, theme.danger),
        None => (UNKNOWN, theme.muted),
    };
    form.outcome(words.say(PROTECTION), "", (words.say(said), ink));
}

/// One conversation: how it stands and what it holds, then its programs.
fn running(form: &mut Form, one: &ThreadResources) {
    let (view, set, words) = (form.view, form.view.set, form.view.set.words);
    let place = form.room(LINE);
    if form.is_near(place) {
        let mut right = place.right();
        let what = (&*one.title, words.say(KILL));
        let wide = sure_wide(form.ui, set, what);
        let kill = Rect::from_min_max(pos2(right - wide, place.top()), place.max);
        if sure_button(form.ui, set, kill, what) {
            form.orders.push(Order::change::<api::resources::KillTree>(ThreadParams { thread_id: one.thread_id }));
        }
        right -= wide + 12.0;
        let cpu = if one.load_available.cpu { cpu(words, one.load.cpu_percent) } else { words.say(UNKNOWN).into() };
        let load = [
            format!("{} {}", one.load.processes, words.say(PROCESSES)),
            cpu,
            if one.load_available.memory { words.weight(one.load.memory_bytes) } else { words.say(UNKNOWN).into() },
        ];
        form.end_words(&mut right, place.center().y, (None, &load.join(" · ")), set.theme.muted);
        stands(form, view.store, one, place.center().y);
        let ground =
            Rect::from_min_max(pos2(place.left() + 14.0, place.top() + 6.0), pos2(right, place.bottom() - 6.0));
        let id = form.ui.scope_id().with("open");
        if press(form.ui, id, ground, &one.title, Look::Bare, set.theme).clicked() {
            form.orders.push(Order::Show(Shown::Thread(one.thread_id)));
        }
        let title =
            set.line(&*one.title, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), ground.width() - 12.0);
        form.ui.painter().galley(ground.left_center() + vec2(6.0, -title.size().y / 2.0), title, set.theme.foreground);
    }
    for process in &one.live {
        program(form, process);
    }
    if !one.live.is_empty() {
        form.more(6.0);
    }
}

fn stands(form: &Form, store: &Store, one: &ThreadResources, middle: f32) {
    let (left, set) = (form.ui.max_rect().left() + PAD, form.view.set);
    match store.thread(one.thread_id).map(|thread| order::state(thread).0) {
        // The page is looked at for a while: nothing turns in it.
        Some(State::Works) => {
            form.ui.painter().circle_filled(pos2(left + 6.0, middle), 4.0, set.theme.accent_text);
        }
        Some(state) => state::mark(form.ui, set, state, pos2(left + 6.0, middle)),
        None => {}
    }
}

/// How busy the processors are. A little is not nothing.
pub fn cpu(words: &Words, percent: f32) -> String {
    let digits = usize::from((0.05..9.95).contains(&percent));
    let said = format!("{percent:.digits$}");
    if words.french { format!("{}\u{a0}%", said.replace('.', ",")) } else { format!("{said}%") }
}

/// A program by its name, with the command that began it, its number and how long it has run.
fn program(form: &mut Form, one: &ProcessRecord) {
    let place = form.more(38.0);
    if !form.is_near(place) {
        return;
    }
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let place = place.with_min_x(place.left() + 20.0);
    let (name, command) = (crate::runs::file(&one.exe), one.command_line.as_ref().unwrap_or(&one.exe));
    let since = elapsed(words, one.started_at, Time::now());
    let end = format!("PID {} · {since}", one.pid);
    let read = form.ui.interact(place, form.ui.scope_id().with(("process", one.pid)), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}, {end}, {command}")));
    let end = set.line(end, Theme::text(Face::Text, TEXT_META, theme.muted), place.width() / 2.0);
    let room = place.width() - end.size().x - 16.0;
    let title = set.line(name, Theme::text(Face::Mono, TEXT_META, theme.foreground), room);
    let under = set.line(command, Theme::text(Face::Mono, 12.0, theme.subtle), room);
    let top = place.center().y - (title.size().y + under.size().y) / 2.0;
    form.ui.painter().galley(
        pos2(place.right() - end.size().x, place.center().y - end.size().y / 2.0),
        end,
        theme.muted,
    );
    form.ui.painter().galley(pos2(place.left(), top + title.size().y), under, theme.subtle);
    form.ui.painter().galley(pos2(place.left(), top), title, theme.foreground);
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
