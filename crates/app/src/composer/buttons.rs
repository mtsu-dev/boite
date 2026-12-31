//! The buttons of the box.

#[cfg(target_os = "android")]
use crate::browser::Whole;
use crate::{
    app::{Order, View},
    chip, dialogs,
    drafts::Written,
    files::Given,
    habits::Control,
    menu, motion, phone,
    sheet::{Look, Setter, meta, press},
    store::Request,
    texts::{ANSWER, COMMANDS, MENTION, Text},
    theme::{Theme, icon},
};
use egui::{Context, Event, Galley, Id, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::path::PathBuf;

pub(super) const DECLINE_SEND: Text = Text("Decline and send", "Refuser et envoyer");
const ATTACH: Text = Text("Attach files", "Joindre des fichiers");
const ATTACH_FOLDER: Text = Text("Attach a folder", "Joindre un dossier");
pub(super) const ADD_TO_MESSAGE: Text = Text("Add to the message", "Ajouter au message");
const WORKTREE: Text = Text("Worktree", "Worktree");
const WORKTREE_ABOUT: Text =
    Text("Start in a git worktree on its own branch", "Démarrer dans un worktree git sur sa propre branche");
const WORKTREE_ON: Text =
    Text("Starts in a git worktree on its own branch", "Démarre dans un worktree git sur sa propre branche");

#[cfg(target_os = "android")]
const NOT_READ: Text = Text("Too large, or could not be read: {}", "Trop gros, ou lecture impossible : {}");
#[cfg(target_os = "android")]
const ONE_LEFT_OUT: Text =
    Text("1 file was left out: 50 go with one message.", "1 fichier n'a pas été pris : un message en contient 50.");
#[cfg(target_os = "android")]
const LEFT_OUT: Text = Text(
    "{} files were left out: 50 go with one message.",
    "{} fichiers n'ont pas été pris : un message en contient 50.",
);

/// How wide the button at the end of the box is while it is a disc.
pub(super) fn disc(ctx: &Context) -> f32 {
    if phone::is_on(ctx) { 40.0 } else { 32.0 }
}

/// What can be added to the message. Gives the sign a mention or a command begins with.
pub(super) fn more(
    ui: &Ui,
    view: &View,
    written: &mut Written,
    center: Pos2,
    orders: &mut Vec<Order>,
) -> Option<&'static str> {
    let (set, words) = (view.set, view.set.words);
    let place = Rect::from_center_size(center, Vec2::splat(if phone::is_on(ui.ctx()) { 44.0 } else { 30.0 }));
    let button = press(ui, Id::unique("add"), place, words.say(ADD_TO_MESSAGE), Look::Bare, set.theme);
    let mark = set.icon(icon::PLUS, 16.0, set.theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    let mut sign = None;
    chip::card(ui, &button, words.say(ADD_TO_MESSAGE), 6, |ui| {
        let key = view.store.chords.label("composer-attach", words.french).unwrap_or_default();
        if menu::keyed(ui, set, icon::PAPERCLIP, words.say(ATTACH), &key) {
            orders.push(Order::Files { folder: false });
        }
        if dialogs::FOLDERS && menu::item(ui, set, icon::FOLDER_UP, words.say(ATTACH_FOLDER)) {
            orders.push(Order::Files { folder: true });
        }
        for (mark, name, key) in [(icon::AT, words.say(MENTION), "@"), (icon::SLASH, words.say(COMMANDS), "/")] {
            if menu::keyed(ui, set, mark, name, key) {
                sign = Some(key);
            }
        }
        // Only a conversation that does not exist yet chooses where it works.
        let project = view.shown.draft().flatten().and_then(|project| view.store.project(project));
        if project.is_some_and(|project| project.repository) && view.store.shows(Control::Worktree) {
            menu::rule(ui, set);
            let on = written.worktree == Some(true);
            let about = words.say(if on { WORKTREE_ON } else { WORKTREE_ABOUT });
            if menu::turned(ui, set, on, (icon::BRANCH, words.say(WORKTREE)), about) {
                written.isolate(!on);
            }
        }
    });
    button.on_hover_text(words.say(ADD_TO_MESSAGE));
    sign
}

/// What another app gave for the box of this conversation.
#[cfg(target_os = "android")]
pub(super) fn handed(ui: &Ui, view: &View, orders: &mut Vec<Order>) {
    let pass = ui.ctx().cumulative_pass_nr();
    let Some(Whole { text, files, lost, rest }) =
        crate::browser::handed(|handed| handed.take((view.seat, view.shown), pass))
    else {
        return;
    };
    let words = view.set.words;
    let left_out = match rest {
        0 => None,
        1 => Some(words.say(ONE_LEFT_OUT).to_string()),
        _ => Some(words.fill(LEFT_OUT, rest)),
    };
    let all = [
        (!text.is_empty()).then_some(Order::Write(text)),
        (!files.is_empty()).then_some(Order::Attach(files)),
        (!lost.is_empty()).then(|| Order::Told(words.fill(NOT_READ, lost.join(", ")))),
        left_out.map(Order::Told),
    ];
    // What the person asked for in this frame can lead to another box.
    orders.splice(..0, all.into_iter().flatten());
}

/// What is dropped on the window or pasted, when it is not text.
pub(super) fn given(ui: &Ui, orders: &mut Vec<Order>) {
    let given: Vec<_> = ui.input(|input| {
        // A folder becomes a project, wherever it is dropped.
        let files = input.raw.dropped_files.iter().map(|file| PathBuf::from(file.path())).filter(|path| !path.is_dir());
        let dropped = files.map(Given::Path);
        let pasted = input.events.iter().filter_map(|event| match event {
            Event::PasteImage(picture) => Some(Given::Picture(picture.clone())),
            _ => None,
        });
        dropped.chain(pasted).chain(dialogs::lent()).collect()
    });
    if !given.is_empty() {
        orders.push(Order::Attach(given));
    }
}

/// How wide the button at the end of the box is for what is asked and written.
pub(super) fn send_wide(view: &View, asked: Option<&Request>, written: Option<&Written>) -> f32 {
    let name = match asked {
        Some(Request::Question(_)) => ANSWER,
        Some(Request::Permission(_)) if written.is_some_and(Written::is_ready) => DECLINE_SEND,
        _ => return disc(view.set.ctx),
    };
    worded_wide(&meta(view.set, view.set.words.say(name), view.set.theme.foreground))
}

fn worded_wide(said: &Galley) -> f32 {
    said.size().x + 30.0
}

/// The button at the end of the box, a disc. `strong` when it sends.
pub(super) fn round(ui: &Ui, set: &Setter, right: Pos2, icon: char, name: &str, strong: bool) -> bool {
    let theme = set.theme;
    let disc = disc(ui.ctx());
    let rect = Rect::from_min_size(pos2(right.x - disc, right.y - disc / 2.0), Vec2::splat(disc));
    let pressed = press(ui, ui.scope_id().with(name), rect, name, Look::Drawn, theme).on_hover_text(name);
    let (ground, ink) = match (strong, icon) {
        (true, _) => (theme.accent, theme.accent_ink),
        (false, icon::SQUARE) => (theme.active, theme.foreground),
        (false, _) => (theme.active, theme.faint),
    };
    let id = pressed.id;
    let ground = motion::tint(ui.ctx(), id.with("ground"), ground, motion::TURN);
    let ink = motion::tint(ui.ctx(), id.with("ink"), ink, motion::TURN);
    // It gives a little under the finger, unless there is nothing to do yet.
    let gives = (strong || icon == icon::SQUARE) && pressed.is_pointer_button_down_on();
    let size = 1.0 - 0.06 * motion::light(ui.ctx(), id, gives);
    ui.painter().circle_filled(rect.center(), disc / 2.0 * size, ground);
    // These two are drawn with a wider line than the others.
    let at = |x: f32, y: f32| rect.center() + vec2(x, y) * (16.0 / 24.0 * size);
    let line = |wide: f32| Stroke::new(wide * 16.0 / 24.0 * size, ink);
    match icon {
        icon::SQUARE => {
            let square = Rect::from_two_pos(at(-9.0, -9.0), at(9.0, 9.0));
            ui.painter().rect_stroke(square, 1, line(2.5), StrokeKind::Middle);
        }
        icon::ARROW_UP => {
            ui.painter().line(vec![at(-7.0, 0.0), at(0.0, -7.0), at(7.0, 0.0)], line(2.25));
            ui.painter().line_segment([at(0.0, 7.0), at(0.0, -7.0)], line(2.25));
        }
        _ => {
            let icon = set.icon(icon, 16.0, ink);
            ui.painter().galley(rect.center() - icon.size() / 2.0, icon, ink);
        }
    }
    pressed.clicked()
}

/// The same button when what it does has to be read. Without a look, there is nothing to do yet.
pub(super) fn worded(ui: &Ui, set: &Setter, right: Pos2, name: &str, look: Option<Look>) -> bool {
    let theme = set.theme;
    let (ground, ink) = match look {
        Some(Look::Primary) => (theme.accent, theme.accent_ink),
        Some(_) => (theme.surface_2, theme.foreground),
        None => (theme.surface_2, theme.suggestion),
    };
    let said = meta(set, name, ink);
    let size = vec2(worded_wide(&said), disc(ui.ctx()));
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - size.y / 2.0), size);
    let pressed = press(ui, ui.scope_id().with("answer"), rect, name, Look::Drawn, theme);
    ui.painter().rect(rect, size.y / 2.0, ground, Theme::hairline(ground.blend(theme.border)), StrokeKind::Inside);
    ui.painter().galley(rect.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}
