//! A workflow in the place of the list: how far it is, what a person does to it, and under that its steps, or one of
//! them at length.

use super::{
    list,
    said::{self, Worked},
    step::Details,
};
use crate::{
    app::{Order, View, late},
    order::State,
    panel::{Wish, graph::Graph},
    sheet::{Act, Look, Setter, Sheet, Sign, press},
    texts::{PAUSE, RESUME, RETRY, STOP, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{
    RunId, ThreadId, Time,
    team::Profile,
    workflows::{Action, Control, ControlParams, Run, RunStatus},
};
use egui::{Align2, Color32, Id, Key, Modifiers, Popup, Rect, Ui, UiBuilder, pos2, vec2};

const TO_LIST: Text = Text("Back to the subagents", "Retour aux sous-agents");
const TO_GRAPH: Text = Text("Back to the graph", "Retour au graphe");
const STARTED: Text = Text("started {}", "lancé {}");
const HOLDS: Text = Text(
    "Waiting after {}. The steps that follow start when the run continues.",
    "En attente après {}. Les étapes suivantes démarrent quand le workflow continue.",
);
const UNTOLD: Text = Text(
    "The conversation has not received the result: its subagents are paused. It gets it once they are resumed.",
    "La conversation n'a pas reçu le résultat\u{a0}: ses sous-agents sont en pause. Elle le recevra à leur reprise.",
);
pub const CONTINUE: Text = Text("Continue", "Continuer");
const TOKENS: Text = Text(
    "Reported usage from completed turns, including cache reads, cache writes and retries.",
    "Usage transmis par les tours terminés, lectures et écritures du cache et nouvelles tentatives comprises.",
);
pub const LEAVE: &str = "leave";
const HEAD: f32 = 48.0;

/// What its head was laid out from.
type Known = (u64, u64, (u64, usize), u32);

pub struct Followed {
    pub id: RunId,
    graph: Graph,
    step: Option<Details>,
    known: Option<Known>,
    head: Sheet,
    notices: Sheet,
    /// The keyboard was in it, when it was last drawn.
    pub is_held: bool,
    /// It takes the place of what the keyboard was in, if it was.
    arrives: bool,
}

pub fn back() -> Id {
    Id::unique("back from a workflow")
}

/// Tells the core to do something to a run, or to one of its steps.
pub fn control(thread_id: ThreadId, run: &Run, action: Action, step: Option<&str>) -> Order {
    let params = ControlParams { thread_id, run_id: run.id.to_string(), action, step_id: step.map(Into::into) };
    Order::tell::<Control>(params)
}

impl Followed {
    pub fn new(id: RunId) -> Self {
        let (head, notices) = (Sheet::default(), Sheet::default());
        Self { id, graph: Graph::default(), step: None, known: None, head, notices, is_held: false, arrives: true }
    }

    /// Opens a step, leaves it, or opens something of it. Says whether a person is done with the run.
    pub fn flip(&mut self, key: &str) -> bool {
        if let Some(id) = key.strip_prefix("step ") {
            self.step = Some(Details::new(id.into()));
            self.arrives = true;
        } else if key != LEAVE {
            self.step.iter_mut().for_each(|step| step.flip(key));
        } else if let Some(step) = self.step.take() {
            if self.is_held {
                self.graph.wants(step.id);
            }
        } else {
            return true;
        }
        false
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (run, revision, profiles): (&Run, u64, &[Profile]),
        thread: ThreadId,
        orders: &mut Vec<Order>,
    ) {
        let room = ui.max_rect();
        let known = Some((revision, view.store.version, view.set.number(), room.width().to_bits()));
        if self.known != known {
            self.known = known;
            self.head = head(view.set, thread, run, room.width());
            self.notices = notices(view.set, thread, run, room.width());
        }
        let leaves = Order::Panel(Wish::Flip(LEAVE.into()));
        if std::mem::take(&mut self.arrives) && is_held(ui, room) {
            ui.memory_mut(|memory| memory.request_focus(back()));
        }
        if self.is_held {
            late::closes(ui.ctx());
        }
        // Escape took the keyboard off before anything is drawn.
        let escapes = self.is_held
            && !Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if escapes {
            orders.push(leaves.clone());
        }
        let name = view.set.words.say(if self.step.is_some() { TO_GRAPH } else { TO_LIST });
        let place = Rect::from_center_size(room.min + vec2(24.0, HEAD / 2.0), vec2(30.0, 30.0));
        let pressed = press(ui, back(), place, name, Look::Bare, view.set.theme).on_hover_text(name);
        let arrow = view.set.icon(icon::ARROW_LEFT, 15.0, view.set.theme.muted);
        ui.painter().galley(place.center() - arrow.size() / 2.0, arrow, view.set.theme.muted);
        if pressed.clicked() {
            orders.push(leaves);
        }
        self.head.draw(ui, Id::unique("head of a workflow"), room.min, orders);
        let below = room.with_min_y(room.top() + self.head.size.y);
        ui.painter().hline(below.x_range(), below.top(), Theme::hairline(view.set.theme.border));
        ui.scope_builder(UiBuilder::new().max_rect(below).id_salt(run.id), |ui| match &mut self.step {
            Some(step) if run.nodes.iter().any(|node| node.id == step.id) => {
                step.show(ui, view, (run, revision, profiles), (thread, &self.graph.plan, &self.notices), orders);
            }
            _ => self.graph.show(ui, view, (run, revision, profiles), &self.notices, orders),
        });
        self.is_held = escapes || is_held(ui, room);
    }
}

/// Whether the keyboard is in something there.
fn is_held(ui: &Ui, room: Rect) -> bool {
    let focused = ui.memory(egui::Memory::focused).and_then(|id| ui.ctx().read_response(id));
    focused.is_some_and(|held| room.contains(held.rect.center()))
}

/// Its name, what can be done to it, and in a line under them how far it is.
fn head(set: &Setter, thread: ThreadId, run: &Run, width: f32) -> Sheet {
    let (words, theme) = (set.words, set.theme);
    let mut sheet = Sheet::default();
    let mut tools = Vec::new();
    match run.status {
        RunStatus::Running => tools.push((icon::PAUSE, PAUSE, Act::Does(control(thread, run, Action::Pause, None)))),
        RunStatus::Paused => tools.push((icon::PLAY, RESUME, Act::Does(control(thread, run, Action::Resume, None)))),
        RunStatus::Done | RunStatus::Failed | RunStatus::Stopped => {}
    }
    if said::can_retry(run) {
        tools.push((icon::AGAIN, RETRY, Act::Does(control(thread, run, Action::Retry, None))));
    }
    if list::is_live(run) {
        tools.push((icon::SQUARE, STOP, Act::Does(list::stop(words, thread, run))));
    }
    let mut right = width - 24.0;
    for (mark, name, act) in tools.into_iter().rev() {
        sheet.tool(set, pos2(right, HEAD / 2.0), mark, list::named(words, name, &run.name), act);
        right -= 32.0;
    }
    let name = set.line(&*run.name, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), right - 34.0);
    let place = Rect::from_min_size(pos2(48.0, 12.0), name.size());
    sheet.mark(Align2::LEFT_TOP, place.min, name);
    sheet.told(place, &*run.name, true);

    let state = match run.status {
        RunStatus::Running => State::Works,
        RunStatus::Paused => State::Queued,
        RunStatus::Failed => State::Failed,
        RunStatus::Stopped => State::Stopped,
        RunStatus::Done => State::New,
    };
    let is_marked = run.status != RunStatus::Done;
    if is_marked {
        sheet.sign(pos2(23.0, HEAD + 9.0), Sign::State(state));
    }
    let all = || run.nodes.iter().flat_map(|node| &node.instances);
    let is_measured = run.nodes.iter().any(|node| node.usage.is_some());
    let used = Some(run.usage.tokens()).filter(|used| is_measured || *used > 0);
    let is_part = run.nodes.iter().any(|node| node.usage_partial == Some(true));
    let time = said::worked(
        run.nodes.iter().flat_map(|node| node.instances.iter().chain(node.previous.iter().flatten())),
        Time::now(),
    );
    let took = match time {
        Worked::For(from, to) => Some(list::span(words, from, to)),
        Worked::Since(_) | Worked::Never => None,
    };
    let told = [
        Some(words.say(said::stands(run.status)).to_string()),
        Some(list::progress(words, run)),
        took,
        Some(said::tokens(words, all(), used, is_part)),
        Some(words.fill(STARTED, words.clock(run.created_at))),
    ];
    let left = if is_marked { 36.0 } else { 18.0 };
    let room = width - left - if matches!(time, Worked::Since(_)) { 84.0 } else { 18.0 };
    let told = told.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let told = set.text(told, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let (tall, place) = (told.size().y, Rect::from_min_size(pos2(left, HEAD - 1.0), told.size()));
    sheet.text(place.min, told);
    sheet.told(place, words.say(TOKENS), true);
    if let Worked::Since(since) = time {
        sheet.clock(set, Align2::RIGHT_CENTER, pos2(width - 18.0, HEAD + 9.0), since, false);
    }
    // Runs of one plan have one name: this tells them apart.
    let id = set.line(run.id.to_string(), Theme::text(Face::Mono, 12.0, theme.subtle), width - 36.0);
    sheet.text(pos2(18.0, HEAD + tall + 1.0), id);
    sheet.size.y = HEAD + tall + 28.0;
    sheet
}

/// What a person has to know of it before its steps, each with what they can do about it.
fn notices(set: &Setter, thread: ThreadId, run: &Run, width: f32) -> Sheet {
    let (words, theme) = (set.words, set.theme);
    let mut sheet = Sheet::default();
    if let Some(error) = run.error.as_ref().filter(|_| run.status != RunStatus::Done) {
        let retry = said::can_retry(run).then(|| (words.say(RETRY), control(thread, run, Action::Retry, None)));
        let error = said::run_error(words, run, error);
        notice(&mut sheet, set, width, (icon::ALERT, theme.danger, &error), retry);
    }
    let held: Vec<_> = run.nodes.iter().filter(|node| said::is_held(run, node)).map(said::title).collect();
    if !held.is_empty() {
        let goes = (words.say(CONTINUE), control(thread, run, Action::Continue, None));
        notice(&mut sheet, set, width, (icon::PAUSE, theme.live, &words.fill(HOLDS, held.join(", "))), Some(goes));
    }
    if run.delivery_error.is_some() {
        notice(&mut sheet, set, width, (icon::ALERT, theme.danger, words.say(UNTOLD)), None);
    }
    sheet
}

fn notice(
    sheet: &mut Sheet,
    set: &Setter,
    width: f32,
    (mark, ink, text): (char, Color32, &str),
    act: Option<(&str, Order)>,
) {
    let theme = set.theme;
    let top = sheet.size.y + 12.0;
    let text = set.text(text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), width - 32.0 - 52.0);
    let tall = text.size().y + 20.0 + if act.is_some() { 38.0 } else { 0.0 };
    let place = Rect::from_min_size(pos2(16.0, top), vec2(width - 32.0, tall));
    sheet.fill(place, RADIUS_MD, theme.surface_2, ink.gamma_multiply(0.45));
    sheet.mark(Align2::CENTER_CENTER, place.min + vec2(20.0, 20.0), set.icon(mark, 15.0, ink));
    sheet.text(place.min + vec2(38.0, 10.0), text);
    if let Some((name, order)) = act {
        sheet.button(set, place.right() - 10.0, place.bottom() - 25.0, name, Look::Outline, order);
    }
}
