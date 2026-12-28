//! What the card of the work shows: how it stands, the tasks, what the turn left, and its steps from the last one.

use super::{CHECKS, Status};
use crate::{
    app::{Order, View},
    captured, edits, menu, ongoing,
    order::Row,
    panel::{Surface, TRACE, Wish},
    runs::{self, Fold, under},
    said::{Scene, Shapes},
    sheet::{Setter, Sheet, meta},
    shown,
    store::Conversation,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    times::elapsed,
};
use api::{
    TurnId,
    messages::{Part, Role},
    threads::Thread,
};
use egui::{Align2, Color32, Id, Rect, Sense, Ui, pos2, vec2};
use std::{collections::HashSet, sync::Arc};

const LEFT: Text = Text("Captures and results", "Captures et résultats");
const LOG: Text = Text("Steps and logs", "Étapes et journaux");
const MORE: Text = Text("Show earlier steps", "Voir les étapes précédentes");
const ACTIVE: Text = Text("Active processes: {}", "Processus actifs\u{a0}: {}");
/// How many steps show at first, and how many more each time.
const STEPS: usize = 6;

/// What the person opened in the card: the conversation behind it stays as it is.
#[derive(Clone, Default)]
struct Held {
    folds: Arc<HashSet<Fold>>,
    more: usize,
}

pub(super) fn show(
    ui: &mut Ui,
    view: &View,
    (thread, open): (&Thread, &Conversation),
    row: &Row,
    orders: &mut Vec<Order>,
) {
    let (set, width) = (view.set, ui.available_width());
    ui.ctx().request_repaint_after_secs(1.0);
    let id = Id::unique(("work", thread.id, "held"));
    let mut held: Held = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let mut asked = Vec::new();
    let mut put = |ui: &mut Ui, name: &str, sheet: &Sheet| {
        let place = ui.allocate_exact_size(vec2(width, sheet.size.y), Sense::hover()).0;
        sheet.draw(ui, id.with(name), place.min, &mut asked);
    };

    put(ui, "stands", &stands(view, thread, row, width));
    for watch in &thread.pull_request_watches {
        if menu::item(ui, set, icon::PULL_OPEN, &set.words.fill(CHECKS, watch.number)) {
            orders.push(Order::Visit(format!("{}/checks", watch.url)));
        }
    }
    put(ui, "tasks", &tasks(view, open, width));

    let (folds, shapes) = (held.folds.clone(), Shapes::default());
    let scene = Scene {
        set,
        store: view.store,
        open,
        width,
        parent: None,
        folds: &folds,
        shapes: &shapes,
        wave: false,
        cards: &[],
        failed: None,
        unread: None,
    };
    let turn = open.running().or(open.turns.last()).map(|turn| turn.id);
    if let Some(turn) = turn {
        put(ui, "left", &left(&scene, turn, width));
        let most = STEPS * (held.more + 1);
        let (steps, count) = runs::log(&scene, turn, most, width);
        if count > 0 {
            let mut log = title(set, set.words.say(LOG));
            under(&mut log, &steps, 0.0);
            put(ui, "log", &log);
        }
        if count > most && menu::wider(ui, set, set.words.say(MORE)) {
            held.more += 1;
        }
    }
    let active = thread.load.map(|load| set.words.fill(ACTIVE, load.processes)).unwrap_or_default();
    let (mark, name) = (icon::CPU, set.words.say(TRACE));
    let trace =
        if active.is_empty() { menu::item(ui, set, mark, name) } else { menu::told(ui, set, mark, name, &active) };
    if trace {
        orders.push(Order::Panel(Wish::Show(Surface::Trace)));
        ui.close();
    }

    for order in asked {
        let Order::Fold(fold) = order else {
            orders.push(order);
            continue;
        };
        let folds = Arc::make_mut(&mut held.folds);
        if !folds.remove(&fold) {
            folds.insert(fold);
            orders.extend(edits::changers(open, fold).into_iter().map(Order::Whole));
        }
    }
    ui.data_mut(|data| data.insert_temp(id, held));
}

/// How the work stands, on a ground of its own.
fn stands(view: &View, thread: &Thread, row: &Row, width: f32) -> Sheet {
    let (set, theme, mut sheet) = (view.set, view.set.theme, Sheet::default());
    let status = Status::of(view, thread, row, api::Time::now());
    let spent = meta(set, status.spent.unwrap_or_default(), theme.muted);
    let room = width - 36.0 - spent.size().x;
    let phase = set.text(status.phase, Theme::text(Face::Title, TEXT_BODY, theme.foreground), room);
    let tops = std::iter::once((phase, theme.foreground));
    let lines = status.lines.into_iter().map(|line| {
        let format = Theme::text(Face::Text, TEXT_META, theme.foreground);
        (set.text(line, format, width - 24.0), theme.foreground)
    });
    let said: Vec<_> = tops.chain(lines).collect();
    let tall: f32 = said.iter().map(|(said, _)| said.size().y + 4.0).sum();
    let ground = Rect::from_min_size(pos2(0.0, 6.0), vec2(width, tall + 18.0));
    sheet.fill(ground, RADIUS_MD, theme.active, Color32::TRANSPARENT);
    let mut top = 16.0;
    sheet.note(pos2(width - 12.0 - spent.size().x, top + 2.0), spent);
    for (said, _) in said {
        let tall = said.size().y;
        sheet.text(pos2(12.0, top), said);
        top += tall + 4.0;
    }
    sheet.size = vec2(width, ground.bottom() + 4.0);
    sheet
}

/// What the agent set itself to do, then what it left running.
fn tasks(view: &View, open: &Conversation, width: f32) -> Sheet {
    let (set, theme) = (view.set, view.set.theme);
    let activity = &open.doing.activity;
    let all = if activity.tasks_dismissed { &[][..] } else { &activity.tasks };
    let mut sheet = Sheet::default();
    if !all.is_empty() {
        sheet = title(set, &ongoing::done(set.words, all));
        all.iter().for_each(|task| ongoing::planned(&mut sheet, set, task, width));
    }
    for task in &open.doing.running {
        let middle = sheet.size.y + 14.0;
        let time = meta(set, elapsed(set.words, task.started_at, api::Time::now()), theme.muted);
        let format = Theme::text(Face::Text, TEXT_META, theme.foreground);
        let said = set.line(&task.description, format, width - 60.0 - time.size().x);
        sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(icon::CIRCLE_DASHED, 14.0, theme.accent));
        sheet.text(pos2(39.0, middle - said.size().y / 2.0), said);
        sheet.note(pos2(width - 10.0 - time.size().x, middle - time.size().y / 2.0), time);
        sheet.size.y = middle + 14.0;
    }
    sheet
}

/// The files and the captures of a turn, the last one first.
fn left(scene: &Scene, turn: TurnId, width: f32) -> Sheet {
    let mut sheet = title(scene.set, scene.set.words.say(LEFT));
    let own = |message: &&crate::store::Message| message.head.turn_id == turn && message.head.role != Role::User;
    let mut any = false;
    for message in scene.open.messages.iter().rev().filter(own) {
        for (index, part) in message.parts.iter().enumerate().rev() {
            let one = match part {
                Part::WindowCapture(taken) => Some(captured::card(scene.set, taken, (message.head.id, index), width)),
                Part::Artifact(file) if file.window_capture == Some(true) => None,
                Part::File(_) | Part::Artifact(_) => {
                    shown::file(scene, message.head.id, index, part, vec2(width, 240.0))
                }
                _ => None,
            };
            if let Some(one) = one {
                under(&mut sheet, &one, 0.0);
                sheet.size.y += 8.0;
                any = true;
            }
        }
    }
    if any { sheet } else { Sheet::default() }
}

fn title(set: &Setter, says: &str) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.text(pos2(2.0, 12.0), set.line(says, Theme::text(Face::Title, TEXT_META, set.theme.foreground), 400.0));
    sheet.size.y += 6.0;
    sheet
}
