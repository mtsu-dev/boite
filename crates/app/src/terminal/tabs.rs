//! The head of the drawer: a tab for each shell or few, then what a person does with the one in front.

use super::{
    colours,
    deck::{Deck, PANES, Tab},
    drawer::{Drawer, NAMED, Wish, does},
    lists::{FIND, RECENT},
    marks::base,
};
use crate::{
    app::{Order, View},
    sheet::{Look, icon_button, press},
    texts::Text,
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    terminals::{MOST, TerminalId},
};
use egui::{
    Id, PointerButton, Pos2, Rangef, Rect, ScrollArea, Stroke, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};
use std::sync::PoisonError;

const DOWN: Text = Text("Split down", "Diviser en bas");
const RIGHT: Text = Text("Split right", "Diviser à droite");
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
        let room = Rect::from_min_max(place.min + vec2(8.0, 4.0), pos2(right - 8.0, place.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("shells"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(room));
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
        let cross = if alone { 0.0 } else { CROSS };
        let texts = label.size().x + 8.0 + beside.size().x + if dot.is_some() { 14.0 } else { 0.0 };
        let place = ui.allocate_space(vec2(16.0 + texts + cross, 24.0)).1;
        if front && !alone {
            ui.painter().rect_filled(place, RADIUS_SM, theme.active);
        }
        let ground = place.with_max_x(place.right() - cross);
        let spoken = format!("{name}, {}", beside.text());
        let pressed = press(ui, Id::unique("shell tab").with(number), ground, &spoken, Look::Drawn, theme);
        let mut left = place.left() + 8.0;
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
        let closes = pressed.clicked_by(PointerButton::Middle);
        pressed.on_hover_text(about(view, said));
        if closes || !alone && close(ui, view, number, pos2(place.right() - 12.0, place.center().y)) {
            orders.extend(does(Wish::Close(number), id));
        }
    }
}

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
        (icon::CLOSE, Text("Close the shell", "Fermer le shell"), Some(Wish::Close(deck.at)), true),
        (icon::CHEVRON_DOWN, Text("Hide the terminal", "Masquer le terminal"), Some(Wish::Toggle), true),
        (icon::SQUARE, DOWN, Some(Wish::Split(true)), splits),
        (icon::SQUARE, RIGHT, Some(Wish::Split(false)), splits),
        (icon::PLUS, Text("New terminal", "Nouveau terminal"), Some(Wish::New), more),
        (icon::CLOCK, RECENT, None, true),
        (icon::SEARCH, FIND, None, true),
    ];
    let mut right = place.right() - 6.0;
    for (mark, name, wish, on) in all {
        let center = pos2(right - 13.0, place.center().y);
        right -= 28.0;
        if name == RECENT {
            // What is about the shell, then what is about the drawer.
            let line = Rangef::point(center.y).expand(7.0);
            ui.painter().vline(right + 28.0, line, Theme::hairline(view.set.theme.border));
        }
        let pressed = icon_button(ui, view.set, center, mark, 15.0, view.set.words.say(name), on);
        if mark == icon::SQUARE {
            halves(
                ui,
                center,
                name == DOWN,
                Theme::hairline(if on { view.set.theme.muted } else { view.set.theme.faint }),
            );
        }
        match (wish, view.store.shells.get(id).filter(|_| pressed)) {
            (Some(wish), _) if pressed => orders.extend(does(wish, id)),
            (None, Some(shell)) => {
                let look = &mut *shell.look.lock().unwrap_or_else(PoisonError::into_inner);
                look.find = (name == FIND).then(Default::default);
                look.recent = (name == RECENT).then(Default::default);
            }
            _ => {}
        }
    }
    right
}

/// Cuts the square of a split in two.
fn halves(ui: &Ui, center: Pos2, down: bool, ink: Stroke) {
    if down {
        ui.painter().hline(Rangef::point(center.x).expand(5.0), center.y, ink);
    } else {
        ui.painter().vline(center.x, Rangef::point(center.y).expand(5.0), ink);
    }
}
