//! The head of the drawer: a tab for each shell or few, then what a person does with the one in front.

use super::{
    colours,
    deck::{Deck, PANES, Tab},
    drawer::{Drawer, FULL, NAMED, Wish, does},
    lists::{FIND, RECENT},
    marks::base,
};
use crate::{
    app::{Order, View},
    sheet::{Look, press, told_button},
    texts::Text,
    theme::{CONTROL_HEAD, Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    terminals::{MOST, TerminalId},
};
use egui::{
    Id, PointerButton, Pos2, Rangef, Rect, ScrollArea, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};

/// The room of the cross of a tab.
const CROSS: f32 = 22.0;

/// What a tab says of its shell.
struct Said {
    folder: String,
    runs: Option<String>,
    failed: Option<i32>,
}

impl Drawer {
    pub fn head(&self, ui: &mut Ui, view: &View, thread: ThreadId, deck: &Deck, place: Rect, orders: &mut Vec<Order>) {
        let right = buttons(ui, view, TerminalId::Beside(thread, deck.at), deck, place, orders);
        let room = Rect::from_min_max(place.min + vec2(13.0, 4.0), pos2(right, place.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("shells"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(room));
            // The wheel of a mouse goes down, and there is only one way to go.
            ui.style_mut().always_scroll_the_only_direction = true;
            let tabs = ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden);
            tabs.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let alone = deck.tabs.len() == 1;
                    for (nth, tab) in deck.tabs.iter().enumerate() {
                        let shell = if nth == deck.front() && tab.has(deck.at) { deck.at } else { tab.panes[0].0 };
                        self.tab(ui, view, (thread, shell), nth == deck.front(), alone, orders);
                    }
                });
            });
        });
    }

    fn said(&self, view: &View, id: TerminalId, number: u8) -> Said {
        let known = self.running.iter().flatten().find(|(shell, _)| *shell == number);
        let mut said =
            Said { folder: known.map(|(_, folder)| folder.clone()).unwrap_or_default(), runs: None, failed: None };
        if let Some(shell) = view.store.shells.get(id) {
            let live = shell.live.lock();
            (said.runs, said.failed) = (live.running().map(str::to_string), live.failed());
            if !live.folder.is_empty() {
                said.folder.clone_from(&live.folder);
            }
        }
        said
    }

    /// The name of a shell, with what it runs or its folder, and how its last command ended.
    fn tab(&self, ui: &mut Ui, view: &View, of: (ThreadId, u8), front: bool, alone: bool, orders: &mut Vec<Order>) {
        let (set, theme, number, id) = (view.set, view.set.theme, of.1, TerminalId::Beside(of.0, of.1));
        let said = self.said(view, id, number);
        let name = set.words.fill(NAMED, number);
        let ink = if front { theme.foreground } else { theme.muted };
        let label = set.line(&*name, Theme::text(Face::Title, TEXT_META, ink), 200.0);
        let beside = said.runs.as_deref().filter(|runs| !runs.is_empty()).unwrap_or_else(|| base(&said.folder));
        let beside = set.line(beside, Theme::text(Face::Mono, 12.0, theme.muted), 180.0);
        let dot = match (&said.runs, said.failed) {
            (Some(_), _) => Some(theme.accent),
            (None, failed) => failed.map(|_| colours::failed(theme)),
        };
        // One alone is a title, and has no ground.
        let (inset, cross) = if alone { (0.0, 0.0) } else { (8.0, CROSS) };
        let texts = label.size().x + 8.0 + beside.size().x + if dot.is_some() { 14.0 } else { 0.0 };
        let place = ui.allocate_space(vec2(inset + texts + 8.0 + cross, 24.0)).1;
        if front && !alone {
            ui.painter().rect_filled(place, RADIUS_SM, theme.active);
        }
        let ground = place.with_max_x(place.right() - cross);
        let spoken = format!("{name}, {}", beside.text());
        let pressed = press(ui, Id::unique("shell tab").with(number), ground, &spoken, Look::Drawn, theme);
        let mut left = place.left() + inset;
        for galley in [label, beside] {
            let width = galley.size().x;
            ui.painter().galley(pos2(left, place.center().y - galley.size().y / 2.0), galley, theme.foreground);
            left += width + 8.0;
        }
        if let Some(ink) = dot {
            ui.painter().circle_filled(pos2(left + 3.0, place.center().y), 3.0, ink);
        }
        if pressed.clicked() {
            orders.extend(does(Wish::Show(number), id));
        }
        crate::pan::keeps(&pressed);
        let closes = pressed.clicked_by(PointerButton::Middle);
        pressed.on_hover_text(about(view, said));
        if closes || !alone && close(ui, view, number, pos2(place.right() - 12.0, place.center().y)) {
            orders.extend(does(Wish::Close(number), id));
        }
    }
}

const TAB_FULL: Text = Text(
    "A tab holds {} shells at most. Open a new terminal instead.",
    "Un onglet contient au plus {} shells. Ouvrez plutôt un nouveau terminal.",
);

/// The folder of a shell, and what it does or how its last command ended.
fn about(view: &View, said: Said) -> String {
    let words = view.set.words;
    let ended = match (said.runs, said.failed) {
        (Some(_), _) => words.say(Text("A command is running", "Une commande tourne")).to_string(),
        (None, Some(code)) => {
            words.fill(Text("The last command failed (exit {})", "La dernière commande a échoué (code {})"), code)
        }
        (None, None) => return said.folder,
    };
    format!("{}\n{ended}", said.folder)
}

fn close(ui: &Ui, view: &View, number: u8, center: Pos2) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let (id, place) = (Id::unique("shell close").with(number), Rect::from_center_size(center, vec2(20.0, 20.0)));
    let name = set.words.say(Text("Close the tab", "Fermer l'onglet"));
    let pressed = press(ui, id, place, name, Look::Bare, theme);
    let mark = set.icon(icon::CLOSE, 11.0, theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
    pressed.clicked()
}

/// What a person does with the shell in front. Gives where the first of them begins.
fn buttons(ui: &Ui, view: &View, id: TerminalId, deck: &Deck, place: Rect, orders: &mut Vec<Order>) -> f32 {
    let more = deck.shells().count() < MOST as usize;
    let splits = more && deck.tabs.get(deck.front()).is_none_or(|tab: &Tab| tab.panes.len() < PANES);
    let all = [
        (icon::CLOSE, Text("Close the shell", "Fermer le shell"), "terminal-close", Some(Wish::Close(deck.at)), true),
        (icon::CHEVRON_DOWN, Text("Hide the terminal", "Masquer le terminal"), "terminal", Some(Wish::Toggle), true),
        (icon::ROWS, Text("Split down", "Diviser en bas"), "terminal-split-vertical", Some(Wish::Split(true)), splits),
        (icon::COLUMNS, Text("Split right", "Diviser à droite"), "terminal-split", Some(Wish::Split(false)), splits),
        (icon::PLUS, Text("New terminal", "Nouveau terminal"), "terminal-new", Some(Wish::New), more),
        (icon::HISTORY, RECENT, "terminal-history", None, true),
        (icon::SEARCH, FIND, "terminal-find", None, true),
    ];
    let mut right = place.right() - 7.0;
    for (mark, name, key, wish, on) in all {
        if name == RECENT {
            // What is about the shell, then what is about the drawer.
            let line = Rangef::point(place.center().y).expand(7.0);
            ui.painter().vline(right - 2.0, line, Theme::hairline(view.set.theme.border));
            right -= 13.0;
        }
        let center = pos2(right - CONTROL_HEAD / 2.0, place.center().y);
        right -= CONTROL_HEAD + 8.0;
        let size = if name == FIND { 14.0 } else { 15.0 };
        let said = view.set.words.say(name);
        let words = view.set.words;
        let hint = match on {
            true => view.store.chords.hint(said, key, words.french),
            false if more => format!("{said}\n{}", words.fill(TAB_FULL, PANES)),
            false => format!("{said}\n{}", words.fill(FULL, MOST)),
        };
        let pressed = told_button(ui, view.set, center, (mark, size), (said, &hint), on);
        match (wish, view.store.shells.get(id).filter(|_| pressed)) {
            (Some(wish), _) if pressed => orders.extend(does(wish, id)),
            (None, Some(shell)) => {
                let look = &mut *shell.look.lock();
                look.find = (name == FIND).then(Default::default);
                look.recent = (name == RECENT).then(Default::default);
            }
            _ => {}
        }
    }
    right
}
