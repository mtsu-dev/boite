//! How the work of a conversation goes: a word on it where the pointer rests, in the list and in the title bar, and a
//! card that opens on its tasks, what it left and each of its steps.

mod card;

use super::{awaited, chips::CHECKS};
use crate::{
    app::{Order, Shown, View},
    menu,
    order::{self, Row, State},
    popover::Popover,
    texts::{CLOSE, MEMORY, Text, WORK_DETAILS, WORKING_WORD},
    theme::{RADIUS_LG, icon, raised},
    times::elapsed,
    words::Words,
};
use api::{
    ThreadId, Time,
    pulls::PullRequestWatch,
    threads::{Phase, Thread},
};
use egui::{Id, Popup, PopupCloseBehavior, Pos2, RectAlign, Response, SetOpenCommand, Ui};

const OF: Text = Text("Work details for {}", "Suivi de {}");
const HINT: Text = Text("Open steps, logs and results", "Voir les étapes, les journaux et les résultats");
const TURN: Text = Text("Turn total {}", "Tour complet {}");
const TOTAL: Text = Text("{} in total", "{} au total");
const WAITED: Text = Text("Wait time {}", "En attente depuis {}");
const STEP: Text = Text("This step {}", "Étape en cours depuis {}");
const CHANGE: Text = Text("Last change {} ago", "Dernier changement il y a {}");
const CHECKED: Text = Text("Last checked {} ago", "Dernière vérification il y a {}");
const ENDED: Text = Text("No active work", "Aucun travail en cours");
const NEXT_WORD: Text = Text("Next: provider response", "En attente de la réponse du fournisseur");
const NEXT_TOOL: Text = Text("Next: tool result", "En attente du résultat de l'outil");
const NEXT_ANSWER: Text = Text("Next: your answer", "Votre réponse est attendue");
const NEXT_CHECK: Text = Text("Next: check result", "En attente du résultat des vérifications");
const NEXT_QUEUE: Text = Text("Next: merge queue update", "En attente de la file de fusion");
const WIDE: f32 = 450.0;

/// The conversation whose card was asked for from the list, until its button is there to open it.
fn asked() -> Id {
    Id::unique("work asked for")
}

/// Whether something goes on in it, so that there is something to follow.
fn goes(row: &Row) -> bool {
    row.state.is_busy() || row.state == State::Waits
}

/// The button of a row of the list. It leads to the conversation, and opens the card there.
pub fn of_row(ui: &Ui, view: &View, thread: &Thread, row: &Row, (id, at): (Id, Pos2), orders: &mut Vec<Order>) -> bool {
    if !view.store.follows || thread.archived || !goes(row) {
        return false;
    }
    if button(ui, view, thread, row, (id, at)).clicked() {
        ui.data_mut(|data| data.insert_temp(asked(), thread.id));
        ui.ctx().request_repaint();
        orders.push(Order::Show(Shown::Thread(thread.id)));
    }
    true
}

/// The button of the title bar, with its card. Says whether it is there: it stays as long as the card is open.
pub(super) fn show(ui: &Ui, view: &View, thread: &Thread, at: Pos2, orders: &mut Vec<Order>) -> bool {
    let (id, row) = (Id::unique(("work", thread.id)), Row::one(view.store, thread));
    let popup = id.with("popup");
    if !view.store.follows || !(goes(&row) && !thread.archived || Popup::is_id_open(ui.ctx(), popup)) {
        return false;
    }
    let pressed = button(ui, view, thread, &row, (id, at));
    // What it shows is what is on screen, which may still be on its way.
    let Some(open) = view.store.open.as_ref().filter(|open| open.thread == thread.id) else {
        return true;
    };
    let wanted = ui.data(|data| data.get_temp::<ThreadId>(asked())) == Some(thread.id);
    if wanted {
        ui.data_mut(|data| data.remove::<ThreadId>(asked()));
    }
    let popup = menu::fixed(Popup::menu(&pressed).id(popup), &pressed).align(RectAlign::BOTTOM_END).gap(6.0);
    let popup = if wanted { popup.open_memory(SetOpenCommand::Bool(true)) } else { popup };
    let frame = raised(&ui.ctx().style_of(ui.ctx().theme())).corner_radius(RADIUS_LG).inner_margin(0);
    popup.frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let most = (ui.ctx().content_rect().height() - 160.0).min(580.0);
        let words = view.set.words;
        let title = words.say(WORK_DETAILS);
        let head = Popover {
            mark: icon::ACTIVITY,
            title,
            wide: WIDE,
            end: None,
            near: None,
            busy: false,
            foot: None,
            pulled: None,
        };
        let top = ui.next_widget_position();
        // A popup is 400 high at first, and would stay so.
        ui.set_max_height(most + 60.0);
        head.fill(ui, view.set, most, orders, |ui, orders| card::show(ui, view, (thread, open), &row, orders));
        let close = egui::pos2(top.x + WIDE - 26.0, top.y + 20.5);
        if menu::small(ui, view.set, id.with("close"), close, icon::CLOSE, words.say(CLOSE)).clicked() {
            ui.close();
        }
    });
    true
}

/// Its name is that of the conversation, and what it says of the work is under the pointer.
fn button(ui: &Ui, view: &View, thread: &Thread, row: &Row, (id, at): (Id, Pos2)) -> Response {
    let words = view.set.words;
    let pressed = menu::bare(ui, view.set, id, at, icon::ACTIVITY, &words.fill(OF, &thread.title));
    pressed.on_hover_ui(|ui| {
        ui.ctx().request_repaint_after_secs(1.0);
        ui.set_max_width(320.0);
        let status = Status::of(view, thread, row, Time::now());
        ui.strong(match &status.spent {
            Some(spent) => format!("{} · {spent}", status.phase),
            None => status.phase,
        });
        status.lines.iter().for_each(|line| drop(ui.label(line)));
        ui.weak(words.say(HINT));
    })
}

/// How the work stands, in words.
struct Status {
    phase: String,
    spent: Option<String>,
    lines: Vec<String>,
}

impl Status {
    fn of(view: &View, thread: &Thread, row: &Row, now: Time) -> Self {
        let words = view.set.words;
        let since = |from: Time| elapsed(words, from, now);
        let wait = awaited(view, thread, row);
        let progress = thread.progress.as_ref().filter(|_| row.state == State::Works);
        let phase = match (&wait, progress.map(|progress| progress.phase), row.state) {
            (Some((what, _)), ..) => what.clone(),
            (None, Some(phase), _) => words.phase(phase).unwrap_or(words.say(WORKING_WORD)).into(),
            (None, None, State::Rests | State::New) => words.say(ENDED).into(),
            (None, None, state) => words.state(state).unwrap_or_default().into(),
        };
        let crew = crew(view, thread, now);
        let spent = match (thread.running_since.filter(|_| row.state.is_busy()), &wait) {
            (Some(from), _) => Some(words.fill(TURN, since(from))),
            (None, Some(_)) if crew.len() > 1 => Some(words.fill(TOTAL, words.lasted(crew.iter().sum()))),
            (None, Some((_, from))) => Some(words.fill(WAITED, since(*from))),
            (None, None) => None,
        };
        let mut lines = Vec::new();
        if let Some(load) = thread.load.filter(|_| goes(row)) {
            lines.push(format!(
                "CPU {} · {} {}",
                words.percent(f64::from(load.cpu_percent) / 100.0),
                words.say(MEMORY),
                words.weight(load.memory_bytes)
            ));
        }
        if let Some(progress) = progress {
            lines.extend(progress.detail.iter().map(|detail| detail.trim().to_owned()).filter(|said| !said.is_empty()));
            let from = if progress.phase == Phase::Waiting { WAITED } else { STEP };
            lines.push(words.fill(from, since(progress.since)));
            lines.push(words.fill(CHANGE, since(progress.at)));
        } else if let Some((_, from)) = wait.filter(|_| thread.running_since.is_some()) {
            lines.push(words.fill(WAITED, since(from)));
        }
        let next = match progress.map(|progress| progress.phase) {
            _ if row.state == State::Waits => Some(NEXT_ANSWER),
            Some(Phase::Tool) => Some(NEXT_TOOL),
            Some(Phase::Waiting) => Some(NEXT_WORD),
            _ => None,
        };
        lines.extend(next.map(|next| words.say(next).to_owned()));
        lines.extend(thread.pull_request_watches.iter().map(|watch| watched(words, watch, now)));
        Self { phase, spent, lines }
    }
}

/// How long each of its subagents has been at work, in seconds.
fn crew(view: &View, thread: &Thread, now: Time) -> Vec<f32> {
    let own = view.store.threads.iter().filter(|other| other.parent_thread_id == Some(thread.id) && !other.archived);
    let since = own.map(order::state).filter(|(state, _)| state.is_busy()).filter_map(|(_, since)| since);
    since.map(|from| (now.0 - from.0).max(0) as f32 / 1000.0).collect()
}

/// What was last seen of a pull request, when, and what comes next.
fn watched(words: &Words, watch: &PullRequestWatch, now: Time) -> String {
    let mut said = vec![format!("#{}", watch.number)];
    if let Some(seen) = &watch.seen {
        said.push(words.checks_of(seen.checks.total, seen.checks.running, seen.checks.failed));
        said.push(words.fill(CHECKED, elapsed(words, seen.checked_at, now)));
        let next = match watch.paused {
            None if seen.checks.running > 0 => Some(NEXT_CHECK),
            None if seen.queue.is_some() => Some(NEXT_QUEUE),
            _ => None,
        };
        said.extend(next.map(|next| words.say(next).to_owned()));
    }
    said.retain(|part| !part.is_empty());
    said.join(" · ")
}
