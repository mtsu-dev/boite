//! The line over the box while a conversation waits for those it gave work to: how many, how far they are and since
//! when, a row for each of them over it once it is open, and the button that stops them. What each does stands on the
//! cards: the line says it only while none is in view.

use super::say;
use crate::{
    agents,
    app::{Order, View},
    crew::{self, On},
    panel::{self, Surface, Wish},
    row::is_out,
    sheet::{Look, Setter, Sheet, meta, press},
    store::Conversation,
    team::{self, Member, State},
    texts::{STOP_CREW, STOP_CREW_HINT, Text},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::{
    RunId, Time,
    activity::CourseStatus,
    messages::NativeStatus,
    team::NativeSource,
    turns::Turn,
    workflows::{Run, RunStatus},
};
use egui::{Align2, Color32, Galley, Id, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, text::TextFormat, vec2};
use std::{sync::Arc, time::Duration};

const TALL: f32 = 34.0;
const PILL: f32 = 28.0;
const MIDDLE: f32 = TALL / 2.0;
const PAD: f32 = 10.0;
const GAP: f32 = 7.0;
/// The mark of an agent, and how much of it the next one leaves.
const MARK: f32 = 20.0;
const SHOWS: f32 = 15.0;
/// So many different agents have their mark.
const MARKS: usize = 4;
/// Under this width, the button that shows them all is its icon. The French words are longer.
const NARROW: (f32, f32) = (520.0, 700.0);
/// Four rows and a half: the half tells that there are more.
const MOST: f32 = crew::ROW * 4.5 + 4.0;
/// A step stands under the name of its workflow.
const IN: f32 = 20.0;
/// One that ended stays this long in its row, in milliseconds.
const STAYS: i64 = 5000;

const SEE: Text = Text("View subagents", "Voir les sous-agents");
const STOP_RUNS: Text = Text("Stop workflows", "Arrêter les workflows");
const STOP_TURN: Text = Text("Stop agent", "Arrêter l'agent");
const STOP_ALL: Text = Text("Stop all", "Tout arrêter");
const STOP_RUNS_HINT: Text = Text(
    "Stops the workflows this conversation waits on. The agent itself is not stopped.",
    "Arrête les workflows que cette conversation attend. L'agent lui-même continue.",
);
const STOP_TURN_HINT: Text = Text("Stops the agent's turn", "Arrête le tour de l'agent");
const STOP_ALL_HINT: Text =
    Text("Stops the agent's turn and everything it waits on", "Arrête le tour de l'agent et tout ce qu'il attend");

/// What the line shows of itself: the button of the box `sends`, the cards in view have `told` what each does, and it is
/// `open`.
pub struct Now<'a> {
    pub sends: bool,
    pub told: bool,
    pub open: &'a mut bool,
}

/// Those that did not end.
struct Waited<'a> {
    busy: Vec<&'a Member>,
    natives: Vec<Member>,
    runs: Vec<&'a Run>,
}

impl<'a> Waited<'a> {
    fn of(view: &View, open: &'a Conversation) -> Self {
        let members = open.team.iter().flat_map(|team| &team.members);
        let provider = view.store.thread(open.thread).map_or("", |thread| &thread.provider_id);
        let natives = open.natives.iter().filter(|native| native.told.status == NativeStatus::Running);
        Self {
            busy: members.filter(|member| member.goes_on()).collect(),
            natives: natives.map(|native| Member::native(open.thread, provider, native)).collect(),
            runs: open.runs.iter().filter(|run| run.status == RunStatus::Running).collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.busy.is_empty() && self.natives.is_empty() && self.runs.is_empty()
    }

    fn since(&self) -> Option<Time> {
        let members = self.busy.iter().copied().chain(&self.natives);
        let from = members.map(|member| member.from.unwrap_or(member.created));
        from.chain(self.runs.iter().map(|run| run.created_at)).min_by_key(|at| at.0)
    }
}

/// What goes on while nothing says so in the conversation: the turn that the button of the box does not stop now, since
/// it `sends`, and those that are waited for. Says how much room the line takes, and the rows that go over it.
pub fn strip(
    ui: &Ui,
    view: &View,
    open: &Conversation,
    now: Now,
    below: Rect,
    orders: &mut Vec<Order>,
) -> (f32, Sheet) {
    let (set, words, width) = (view.set, view.set.words, below.width());
    let on = On { set, store: view.store, still: is_out(view) };
    let waited = Waited::of(view, open);
    let again = open.doing.activity.r#loop.as_ref();
    let loops = again.is_some_and(|again| again.course.status == CourseStatus::Active);
    // Those that an agent runs by itself end with its turn. A command has a process of its own.
    let inside = |native: &api::team::Native| {
        native.told.status == NativeStatus::Running && native.source != Some(NativeSource::Process)
    };
    let holds = open.natives.iter().any(inside);
    let turn = open.running().filter(|_| !on.still && (holds || now.sends && !loops && !open.waits()));
    if waited.is_empty() {
        *now.open = false;
        if turn.is_none() {
            return (0.0, Sheet::default());
        }
    }

    let mut sheet = Sheet::default();
    let mut right = width;
    if let Some((name, hint, order)) = stop(view, open, &waited, turn).filter(|_| !on.still) {
        right = action(&mut sheet, set, right, (Mark::Stop, words.say(name)), true, order);
        sheet.hint(words.say(hint));
    }
    if !waited.is_empty() {
        let is_wide = width >= if words.french { NARROW.1 } else { NARROW.0 };
        let see = Order::Panel(Wish::Show(Surface::Agents));
        right = action(&mut sheet, set, right, (Mark::Icon(icon::CREW), words.say(SEE)), is_wide, see);
    }
    let origin = pos2(below.left(), below.top() - TALL - 2.0);
    let (parts, name) = says(&on, open, &waited, now.told);
    let pill = pill(&on, &mut sheet, &waited, parts, (right - 4.0, *now.open));
    if !waited.is_empty() {
        let place = Rect::from_min_size(origin + vec2(0.0, MIDDLE - PILL / 2.0), vec2(pill, PILL));
        let id = Id::unique("those at work");
        let pressed = press(ui, id, place, &name, Look::Drawn, set.theme).on_hover_text(&name);
        ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(*now.open));
        let (fill, edge) = match pressed.hovered() {
            true => (set.theme.surface_2, set.theme.edge),
            false => (set.theme.card, set.theme.border),
        };
        ui.painter().rect(place, RADIUS_LG, fill, Theme::hairline(fill.blend(edge)), StrokeKind::Inside);
        *now.open ^= pressed.clicked();
    }
    // What there is to stop can change while the button is pressed.
    sheet.about(Id::unique(("ongoing", open.thread)));
    sheet.draw(ui, Id::unique("ongoing"), origin, orders);
    let rows = if *now.open { rows(ui, &on, open, &waited, width) } else { Sheet::default() };
    (TALL + 2.0, rows)
}

/// How high the rows stand over the line, up to where they scroll.
pub fn room(rows: &Sheet) -> f32 {
    rows.size.y.min(MOST)
}

/// The words of the line with their inks, the most telling first, and all of it for who cannot see it. One alone is told
/// by its name and what it does now.
fn says(on: &On, open: &Conversation, waited: &Waited, told: bool) -> (Vec<(String, TextFormat)>, String) {
    let (words, theme) = (on.set.words, on.set.theme);
    let medium = |ink| Theme::text(Face::Medium, TEXT_META, ink);
    let Waited { busy, natives, runs } = waited;
    let agent = || view_agent(on, natives);
    let count = match (busy.len(), runs.len(), natives.len()) {
        (0, 0, count) if count > 0 => words.natives(count, agent(), false),
        (busy, runs, _) => words.waiting_on(busy, runs),
    };
    let mut rest = Vec::new();
    let member = |one: &Member| (one.name.clone(), crew::does(words, one), Some(one.state));
    // How far a workflow is says more than its only step at work.
    let group = |run: &Run| (run.name.clone(), panel::progress(words, run), None);
    let alone = match (&busy[..], &runs[..], &natives[..]) {
        ([one], [], []) => Some(member(one)),
        ([], [], [one]) => Some(member(one)),
        ([], [run], []) => Some(group(run)),
        ([one], [run], []) if open.steps.get(&one.thread) == Some(&run.id) => match one.state {
            State::Waits => Some(member(one)),
            _ => Some(group(run)),
        },
        _ => None,
    };
    if let Some((one, does, state)) = alone {
        let name = format!("{count}. {one}: {does}");
        let mut parts = vec![(one, medium(theme.foreground))];
        // How far a workflow is stands on its card.
        if let Some(state) = state.filter(|_| !told) {
            parts.push((format!("  {does}"), crew::format(theme, state)));
        }
        return (parts, name);
    }
    if !(busy.is_empty() && runs.is_empty() || natives.is_empty()) {
        rest.push((words.natives(natives.len(), agent(), true), Theme::text(Face::Text, TEXT_META, theme.muted)));
    }
    let mut tally = agents::wave(open);
    // One that the core told nothing of yet is at work all the same.
    tally.all = tally.all.max(busy.len() + tally.done + tally.failed + tally.stopped);
    let wave = tally.says(words).into_iter().filter(|(state, _)| !matches!(state, State::Works | State::Stopped));
    let mut wave: Vec<_> = wave.map(|(state, said)| (said, crew::format(theme, state))).collect();
    wave.append(&mut rest);
    let name = [&count].into_iter().chain(wave.iter().map(|(said, _)| said)).cloned().collect::<Vec<_>>().join(", ");
    if told {
        wave.clear();
    }
    let dot = |(said, format): (String, TextFormat)| (format!(" · {said}"), format);
    let ink = if waited.is_empty() { theme.muted } else { theme.foreground };
    (std::iter::once((count, medium(ink))).chain(wave.into_iter().map(dot)).collect(), name)
}

fn view_agent<'a>(on: &On<'a>, natives: &'a [Member]) -> &'a str {
    natives.first().map_or("", |one| on.store.agent(&one.provider))
}

/// Draws what is in the line from its start, whose button ends before `right`. Says how wide that button is.
fn pill(
    on: &On,
    sheet: &mut Sheet,
    waited: &Waited,
    mut parts: Vec<(String, TextFormat)>,
    (right, is_open): (f32, bool),
) -> f32 {
    let (set, theme) = (on.set, on.set.theme);
    let mut left = PAD + 13.0 + GAP;
    let spin = pos2(PAD + 6.0, MIDDLE);
    if on.still {
        sheet.mark(Align2::CENTER_CENTER, spin, set.icon(icon::CIRCLE_DASHED, 12.0, theme.muted));
    } else {
        sheet.spin(spin);
    }
    if waited.is_empty() {
        say(sheet, left, MIDDLE, crew::inks(set, parts, right - left));
        return 0.0;
    }
    // Each has its own mark in the rows once they are there.
    if !is_open {
        left = marks(on, sheet, waited, left);
    }
    // The time keeps the room of its widest digits: the line does not move at each second.
    let since = waited.since().filter(|_| !on.still);
    let mut clock = since.map(|since| {
        let now = set.words.lasted((Time::now().0 - since.0) as f32 / 1000.0);
        let widest: String = now.chars().map(|one| if one.is_ascii_digit() { '0' } else { one }).collect();
        (since, meta(set, widest, theme.subtle).size().x)
    });
    let dot = meta(set, "·", theme.subtle);
    let end = 14.0 + GAP + PAD;
    let timed = |clock: &Option<(Time, f32)>| clock.map_or(0.0, |(_, wide)| wide + dot.size().x + 2.0 * GAP);
    let long = |parts: &[(String, TextFormat)]| crew::inks(set, parts.to_vec(), f32::INFINITY).size().x;
    while parts.len() > 1 && left + long(&parts) + timed(&clock) + end > right {
        parts.pop();
    }
    if left + long(&parts) + timed(&clock) + end > right {
        clock = None;
    }
    let said: Arc<Galley> = crew::inks(set, parts, right - left - timed(&clock) - end);
    let mut at = left + said.size().x;
    sheet.mark(Align2::LEFT_CENTER, pos2(left, MIDDLE), said);
    if let Some((since, wide)) = clock {
        sheet.mark(Align2::LEFT_CENTER, pos2(at + GAP, MIDDLE), dot.clone());
        at += 2.0 * GAP + dot.size().x;
        sheet.clock(set, Align2::LEFT_CENTER, pos2(at, MIDDLE), since, false);
        at += wide;
    }
    let chevron = if is_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP };
    sheet.mark(Align2::LEFT_CENTER, pos2(at + GAP, MIDDLE), set.icon(chevron, 14.0, theme.subtle));
    at + end
}

/// One mark for each agent they run on, or that of a workflow between two of its steps.
fn marks(on: &On, sheet: &mut Sheet, waited: &Waited, left: f32) -> f32 {
    let theme = on.set.theme;
    let providers = crew::providers(waited.busy.iter().copied().chain(&waited.natives));
    let shown = providers.len().clamp(1, MARKS);
    for nth in 0..shown {
        let center = pos2(left + MARK / 2.0 + nth as f32 * SHOWS, MIDDLE);
        // A ring of the ground parts it from the one before.
        sheet.shape(Shape::circle_filled(center, MARK / 2.0 + 1.5, theme.card));
        sheet.shape(Shape::circle_filled(center, MARK / 2.0, theme.surface_3));
        match providers.get(nth) {
            Some(provider) => sheet.sign(center, crew::sign(on.store, provider)),
            None => sheet.mark(Align2::CENTER_CENTER, center, on.set.icon(icon::TEAM, 12.0, theme.muted)),
        }
    }
    left + MARK + (shown - 1) as f32 * SHOWS + GAP
}

/// Each of them with what it does now: the steps under their workflow, then the others. One that just ended stays a
/// moment, with how it ended.
fn rows(ui: &Ui, on: &On, open: &Conversation, waited: &Waited, width: f32) -> Sheet {
    let words = on.set.words;
    let now = Time::now();
    let left = |member: &Member| member.to.map_or(0, |to| to.0 + STAYS - now.0);
    let members = || open.team.iter().flat_map(|team| &team.members);
    let is_shown = |member: &&Member| member.goes_on() || left(member) > 0;
    if let Some(next) = members().filter(|member| !member.goes_on()).map(left).filter(|left| *left > 0).min() {
        ui.ctx().request_repaint_after(Duration::from_millis(next as u64));
    }
    let mut sheet = Sheet::default();
    sheet.size = vec2(width, 4.0);
    let put = |sheet: &mut Sheet, (member, name): (&Member, &str), inside: f32, order: Option<Order>| {
        let tall = crew::tall(words, member);
        let place = Rect::from_min_size(pos2(inside, sheet.size.y), vec2(width - inside, tall));
        crew::row(on, sheet, (member, name), place, order);
        sheet.size.y = place.bottom();
    };
    let of = |member: &Member| open.steps.get(&member.thread).copied();
    let is_live = |id: RunId| open.runs.iter().any(|run| run.id == id && panel::is_live(run));
    let has_steps = |run: &Run| members().filter(is_shown).any(|member| of(member) == Some(run.id));
    for run in open.runs.iter().filter(|run| panel::is_live(run)) {
        if run.status == RunStatus::Running || has_steps(run) {
            group(on, &mut sheet, open, run, width);
            let steps = members().filter(is_shown).filter(|member| of(member) == Some(run.id));
            let mut steps: Vec<_> = steps.map(|member| (step(run, member), member)).collect();
            steps.sort_by_key(|((place, _), member)| (member.state != State::Waits, *place));
            for ((_, name), member) in &steps {
                put(&mut sheet, (member, name), IN, crew::opens(member));
            }
        }
    }
    for member in members().filter(is_shown).filter(|member| of(member).is_none_or(|run| !is_live(run))) {
        put(&mut sheet, (member, &member.name), 0.0, crew::opens(member));
    }
    for native in &waited.natives {
        put(&mut sheet, (native, &native.name), 0.0, Some(Order::Panel(Wish::Show(Surface::Agents))));
    }
    sheet
}

/// The place of a step in the plan of its workflow, and its name there: the row over it says that of the workflow, which
/// the name of its conversation begins with.
fn step(run: &Run, member: &Member) -> (usize, String) {
    let all = run.nodes.iter().flat_map(|node| node.instances.iter().map(move |one| (node, one)));
    match all.enumerate().find(|(_, (_, one))| one.thread_id == Some(member.thread)) {
        Some((place, (node, one))) if one.label.is_empty() => (place, node.title.clone()),
        Some((place, (node, one))) => (place, format!("{} · {}", node.title, one.label)),
        None => (usize::MAX, member.name.clone()),
    }
}

/// The name of a workflow, and how far it is, over its steps.
fn group(on: &On, sheet: &mut Sheet, open: &Conversation, run: &Run, width: f32) {
    let (set, words, theme) = (on.set, on.set.words, on.set.theme);
    let place = Rect::from_min_size(pos2(0.0, sheet.size.y), vec2(width, crew::ROW));
    let middle = place.center().y;
    let progress = panel::progress(words, run);
    crew::press(sheet, place, (&run.name, &progress), &[], Some(Order::Follow(open.thread, run.id)));
    sheet.mark(Align2::CENTER_CENTER, pos2(18.0, middle), set.icon(icon::TEAM, 14.0, theme.muted));
    let right = width - 8.0;
    if !on.still {
        sheet.clock(set, Align2::RIGHT_CENTER, pos2(right, middle), run.created_at, false);
    }
    let parts = [
        (run.name.clone(), Theme::text(Face::Medium, TEXT_META, theme.foreground)),
        (format!("  {progress}"), Theme::text(Face::Text, TEXT_META, theme.muted)),
    ];
    let said = crew::inks(set, parts, right - crew::TIME - 44.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(36.0, middle), said);
    sheet.size.y = place.bottom();
}

/// What the button that stops does, named by how far it reaches.
fn stop(view: &View, open: &Conversation, waited: &Waited, turn: Option<&Turn>) -> Option<(Text, Text, Order)> {
    // The steps of a workflow end with it.
    let is_step = |member: &Member| {
        let of = open.steps.get(&member.thread);
        waited.runs.iter().any(|run| of == Some(&run.id))
    };
    let loose = waited.busy.iter().filter(|member| !is_step(member));
    let busy: Vec<_> = loose.map(|member| (member.thread, &*member.name)).collect();
    let sent = !(busy.is_empty() && waited.runs.is_empty());
    let (name, hint) = match (turn, sent) {
        (Some(_), false) if waited.natives.is_empty() => return Some((STOP_TURN, STOP_TURN_HINT, Order::Stop)),
        (Some(_), false) => return Some((STOP_ALL, STOP_ALL_HINT, Order::Stop)),
        (Some(_), true) => (STOP_ALL, STOP_ALL_HINT),
        (None, true) => match (busy.is_empty(), waited.runs.len()) {
            (false, 0) => (STOP_CREW, STOP_CREW_HINT),
            (false, _) => (STOP_ALL, STOP_CREW_HINT),
            (true, _) => (STOP_RUNS, STOP_RUNS_HINT),
        },
        (None, false) => return None,
    };
    // It stops those of this conversation, and no others of the same team.
    let root = view.store.root(open.thread);
    let order = team::stop_all(view.set.words, root, &busy, root == open.thread, turn, &waited.runs);
    Some((name, hint, order))
}

/// What is before the words of a button.
enum Mark {
    /// A square in a circle, as on the button of the box.
    Stop,
    Icon(char),
}

/// A button with a mark before its words, unless there is no room for them, whose right end is at `right`. Returns its
/// left one.
fn action(
    sheet: &mut Sheet,
    set: &Setter,
    right: f32,
    (mark, name): (Mark, &'static str),
    has_words: bool,
    order: Order,
) -> f32 {
    let ink = set.theme.muted;
    let said = has_words.then(|| meta(set, name, ink));
    let wide = said.as_ref().map_or(32.0, |said| said.size().x + 38.0);
    let place = Rect::from_min_size(pos2(right - wide, 2.0), vec2(wide, TALL - 4.0));
    sheet.press(place, name, Look::Bare, order);
    let center = pos2(place.left() + 16.0, MIDDLE);
    match mark {
        Mark::Stop => {
            sheet.shape(Shape::circle_stroke(center, 6.25, Stroke::new(1.5, ink)));
            sheet.fill(Rect::from_center_size(center, Vec2::splat(5.0)), 1, ink, Color32::TRANSPARENT);
        }
        Mark::Icon(icon) => sheet.mark(Align2::CENTER_CENTER, center, set.icon(icon, 14.0, ink)),
    }
    if let Some(said) = said {
        sheet.mark(Align2::LEFT_CENTER, pos2(place.left() + 28.0, MIDDLE), said);
    }
    place.left() - 4.0
}
