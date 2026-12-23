//! The buttons of the box.

use crate::{
    app::{Order, Shown, View},
    chip,
    drafts::Written,
    files::Given,
    menu,
    sheet::{Look, Setter, meta, press},
    texts::{COMMANDS, MENTION, Text},
    theme::{Theme, icon},
};
use egui::{Event, Id, Pos2, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

const ATTACH: Text = Text("Attach files", "Joindre des fichiers");
const ATTACH_FOLDER: Text = Text("Attach a folder", "Joindre un dossier");
const ADD_TO_MESSAGE: Text = Text("Add to the message", "Ajouter au message");
const WORKTREE: Text = Text("Worktree", "Worktree");
const WORKTREE_ABOUT: Text =
    Text("Start in a git worktree on its own branch", "Démarrer dans un worktree git sur sa propre branche");

/// What can be added to the message. Gives the sign a mention or a command begins with.
pub(super) fn more(
    ui: &Ui,
    view: &View,
    written: &mut Written,
    (center, top): (Pos2, f32),
    orders: &mut Vec<Order>,
) -> Option<&'static str> {
    let (set, words) = (view.set, view.set.words);
    let place = Rect::from_center_size(center, Vec2::splat(30.0));
    let button = press(ui, Id::unique("add"), place, words.say(ADD_TO_MESSAGE), Look::Bare, set.theme);
    let mark = set.icon(icon::PLUS, 16.0, set.theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    let mut sign = None;
    chip::card(ui, &button, top, 6, |ui| {
        for (mark, name, folder) in
            [(icon::PAPERCLIP, words.say(ATTACH), false), (icon::FOLDER_UP, words.say(ATTACH_FOLDER), true)]
        {
            if menu::item(ui, set, mark, name) {
                orders.push(Order::Files { folder });
            }
        }
        for (mark, name, key) in [(icon::AT, words.say(MENTION), "@"), (icon::SLASH, words.say(COMMANDS), "/")] {
            if menu::keyed(ui, set, mark, name, key) {
                sign = Some(key);
            }
        }
        // Only a conversation that does not exist yet chooses where it works.
        let project = if let Shown::Draft(project) = view.shown { view.store.project(project) } else { None };
        if project.is_some_and(|project| project.repository) {
            menu::rule(ui, set);
            let about = Some(words.say(WORKTREE_ABOUT));
            let on = written.worktree == Some(true);
            if menu::choice(ui, set, on, words.say(WORKTREE), about) {
                written.isolate(!on);
            }
        }
    });
    button.on_hover_text(words.say(ADD_TO_MESSAGE));
    sign
}

/// What is dropped on the window or pasted, when it is not text.
pub(super) fn given(ui: &Ui, orders: &mut Vec<Order>) {
    let given: Vec<_> = ui.input(|input| {
        let dropped = input.raw.dropped_files.iter().map(|file| Given::Path(file.path().into()));
        let pasted = input.events.iter().filter_map(|event| match event {
            Event::PasteImage(picture) => Some(Given::Picture(picture.clone())),
            _ => None,
        });
        dropped.chain(pasted).collect()
    });
    if !given.is_empty() {
        orders.push(Order::Attach(given));
    }
}

/// The button at the end of the box, a disc. `strong` when it sends.
pub(super) fn round(ui: &Ui, set: &Setter, right: Pos2, icon: char, name: &str, strong: bool) -> bool {
    let theme = set.theme;
    let rect = Rect::from_min_size(pos2(right.x - 32.0, right.y - 16.0), Vec2::splat(32.0));
    let pressed = press(ui, ui.scope_id().with(name), rect, name, Look::Drawn, theme).on_hover_text(name);
    let (ground, ink) = match (strong, icon) {
        (true, _) => (theme.accent, theme.accent_ink),
        (false, icon::SQUARE) => (theme.active, theme.foreground),
        (false, _) => (theme.active, theme.faint),
    };
    ui.painter().circle_filled(rect.center(), 16.0, ground);
    let icon = set.icon(icon, 16.0, ink);
    ui.painter().galley(rect.center() - icon.size() / 2.0, icon, ink);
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
    let size = vec2(said.size().x + 30.0, 32.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - 16.0), size);
    let pressed = press(ui, ui.scope_id().with("answer"), rect, name, Look::Drawn, theme);
    ui.painter().rect(rect, 16, ground, Theme::hairline(theme.border), StrokeKind::Inside);
    ui.painter().galley(rect.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}
