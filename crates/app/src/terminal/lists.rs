//! What comes over a shell: a search in what it printed, and the commands it ran before.

use super::{keys, lines::seen, live::Live, shell::Shells};
use crate::{
    app::{Order, View},
    palette::answers,
    sheet::{Look, Setter, icon_button, press},
    texts::Text,
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Direction, Point},
    term::search::{Match, RegexIter, RegexSearch},
};
use api::terminals::{History, ShellKind, TerminalId, TerminalParams, Write, WriteParams};
use egui::{
    Align, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Rect, Response, RichText, ScrollArea, StrokeKind,
    TextEdit, Ui, UiBuilder, pos2, vec2,
};
use std::sync::PoisonError;

/// How many are found, and how many commands are listed.
const FOUND: usize = 2000;
const LISTED: usize = 200;
const ROW: f32 = 26.0;

pub const FIND: Text = Text("Find in the terminal", "Chercher dans le terminal");
pub const RECENT: Text = Text("Recent commands", "Commandes récentes");
const KEYS: Text =
    Text("Enter runs it, Shift+Enter puts it at the prompt", "Entrée la lance, Maj+Entrée la met au prompt");

#[derive(Default)]
pub struct Find {
    written: String,
    sought: String,
    search: Option<RegexSearch>,
    all: Vec<Match>,
    at: usize,
}

#[derive(Default)]
pub struct Recent {
    written: String,
    /// The last first, once the core said them.
    commands: Option<Vec<String>>,
    asked: bool,
    at: usize,
}

/// A card at the top right of the shell, in the layer of the drawer.
fn card(ui: &mut Ui, set: &Setter, place: Rect, size: egui::Vec2, inside: impl FnOnce(&mut Ui)) {
    let corner = pos2(place.right() - 18.0 - size.x, place.top() + 6.0);
    let card = Rect::from_min_size(corner, size);
    let _ = ui.interact(card, Id::unique("shell card"), egui::Sense::click());
    ui.painter().rect(card, RADIUS_MD, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
    ui.scope_builder(UiBuilder::new().max_rect(card.shrink(4.0)).layout(Layout::top_down(Align::Min)), inside);
}

/// The field of a card, which has the keyboard as long as the card is there.
fn field(ui: &mut Ui, set: &Setter, written: &mut String, hint: &str, place: Rect) -> Response {
    let edit = TextEdit::singleline(written).id(Id::unique("shell field")).frame(Frame::NONE).margin(Margin::ZERO);
    let edit = edit.font(FontId::proportional(TEXT_META)).text_color(set.theme.foreground);
    let hint = RichText::new(hint).color(set.theme.suggestion).size(TEXT_META);
    let field = ui.place(place, edit.hint_text(hint).desired_width(place.width()));
    if !field.has_focus() {
        field.request_focus();
    }
    field
}

impl Find {
    /// What to mark in the lines in view, and the one the search is at.
    pub fn seen(&mut self, live: &Live) -> (Vec<Match>, Option<Match>) {
        (self.search.as_mut().map(|search| seen(live, search)).unwrap_or_default(), self.all.get(self.at).cloned())
    }

    /// Draws it. Says whether it stays.
    pub fn show(&mut self, ui: &mut Ui, set: &Setter, live: &mut Live, place: Rect) -> bool {
        let pressed = |with, key| isize::from(ui.input_mut(|input| input.consume_key(with, key)));
        // The one before is further up: it comes next from the prompt.
        let mut by = pressed(Modifiers::SHIFT, Key::Enter) - pressed(Modifiers::NONE, Key::Enter);
        let mut stays = pressed(Modifiers::NONE, Key::Escape) == 0;
        card(ui, set, place, vec2(376.0, 36.0), |ui| {
            let (row, middle) = (ui.max_rect(), ui.max_rect().center().y);
            let written = Rect::from_min_size(pos2(row.left() + 6.0, middle - 9.0), vec2(200.0, 22.0));
            field(ui, set, &mut self.written, set.words.say(FIND), written);
            let count = format!("{} / {}", (self.at + 1).min(self.all.len()), self.all.len());
            let count = set.line(count, Theme::text(Face::Text, TEXT_META, set.theme.muted), 80.0);
            let corner = pos2(row.right() - 100.0 - count.size().x, middle - count.size().y / 2.0);
            ui.painter().galley(corner, count, set.theme.muted);
            let button = |nth: f32, mark, text| {
                icon_button(
                    ui,
                    set,
                    pos2(row.right() - 14.0 - nth * 28.0, middle),
                    mark,
                    14.0,
                    set.words.say(text),
                    true,
                )
            };
            by -= isize::from(button(2.0, icon::CHEVRON_UP, Text("Previous match", "Résultat précédent")));
            by += isize::from(button(1.0, icon::CHEVRON_DOWN, Text("Next match", "Résultat suivant")));
            stays &= !button(0.0, icon::CLOSE, Text("Close the search", "Fermer la recherche"));
        });
        if self.sought != self.written {
            self.sought = self.written.clone();
            let sign = |letter: char| if letter.is_ascii_punctuation() { format!("\\{letter}") } else { letter.into() };
            let plain: String = self.sought.chars().map(sign).collect();
            self.search = if plain.is_empty() { None } else { RegexSearch::new(&plain).ok() };
            self.at = usize::MAX;
            self.step(live, 0);
        } else if by != 0 {
            self.step(live, by);
        }
        stays
    }

    /// Looks through all that was printed, and goes to the one before or after, from the last.
    fn step(&mut self, live: &mut Live, by: isize) {
        let screen = &live.screen;
        let last = Point::new(screen.bottommost_line(), screen.last_column());
        let first = Point::new(screen.topmost_line(), Column(0));
        self.all = self.search.as_mut().map_or_else(Vec::new, |search| {
            RegexIter::new(first, last, Direction::Right, screen, search).take(FOUND).collect()
        });
        let count = self.all.len();
        self.at = self.at.min(count.saturating_sub(1)).saturating_add_signed(by);
        self.at = if by < 0 && self.at == 0 && count > 0 { self.at } else { self.at % count.max(1) };
        if let Some(found) = self.all.get(self.at) {
            live.screen.scroll_to_point(*found.start());
        }
        live.version += 1;
    }
}

impl Recent {
    /// Draws it. Says whether it stays.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        id: TerminalId,
        live: &Live,
        place: Rect,
        orders: &mut Vec<Order>,
    ) -> bool {
        if !std::mem::replace(&mut self.asked, true) {
            orders.push(asks(&view.store.shells, id));
        }
        let key = |with, key| ui.input_mut(|input| input.consume_key(with, key));
        let (put, run) = (key(Modifiers::SHIFT, Key::Enter), key(Modifiers::NONE, Key::Enter));
        let escape = key(Modifiers::NONE, Key::Escape);
        let moved = isize::from(key(Modifiers::NONE, Key::ArrowDown)) - isize::from(key(Modifiers::NONE, Key::ArrowUp));
        let found = self.found();
        self.at = self.at.saturating_add_signed(moved).min(found.len().saturating_sub(1));
        let size = vec2((place.width() - 36.0).min(520.0), (place.height() - 12.0).min(300.0));
        let mut taken = (put || run).then_some(self.at);
        card(ui, view.set, place, size, |ui| taken = taken.or(self.list(ui, view.set, &found, moved != 0)));
        let Some(command) = taken.and_then(|taken| found.get(taken)) else { return !escape };
        // What is written at the prompt goes first.
        let clear = match live.shell.as_ref().map(|shell| shell.kind) {
            Some(ShellKind::Cmd) => "\x1b",
            Some(ShellKind::Powershell) if cfg!(windows) => "\x1b[F\x1b[1;5H",
            _ => "\x05\x15",
        };
        let data = format!("{clear}{}{}", keys::paste(command, *live.screen.mode()), if put { "" } else { "\r" });
        orders.push(Order::call::<Write>(WriteParams { id, data }));
        false
    }

    /// The commands that answer what is written, those that begin with it first.
    fn found(&self) -> Vec<String> {
        let written = self.written.trim().to_lowercase();
        let commands = self.commands.iter().flatten().filter(|command| answers(command, &written));
        let mut found: Vec<String> = commands.cloned().collect();
        found.sort_by_key(|command| !command.to_lowercase().starts_with(&written));
        found.truncate(LISTED);
        found
    }

    /// The inside of the card. Gives the command that was pressed.
    fn list(&mut self, ui: &mut Ui, set: &Setter, found: &[String], moved: bool) -> Option<usize> {
        let room = ui.max_rect();
        let head = Rect::from_min_size(room.min + vec2(6.0, 5.0), vec2(room.width() - 12.0, 18.0));
        let hint = set.words.say(Text("Search commands", "Chercher une commande"));
        if field(ui, set, &mut self.written, hint, head).changed() {
            self.at = 0;
        }
        let line = |ui: &Ui, text: Text, top: f32| {
            let ink = set.theme.muted;
            let said = set.line(set.words.say(text), Theme::text(Face::Text, TEXT_META - 1.0, ink), head.width());
            ui.painter().galley(pos2(head.left(), top), said, ink);
        };
        let rows = room.with_min_y(head.bottom() + 8.0).with_max_y(room.bottom() - 22.0);
        line(ui, KEYS, rows.bottom() + 2.0);
        if found.is_empty() {
            let why = match self.commands.as_deref() {
                None => Text("Reading the history", "Lecture de l'historique"),
                Some([]) => Text(
                    "No command in this shell's history yet",
                    "Aucune commande dans l'historique de ce shell pour l'instant",
                ),
                Some(_) => Text("No command matches", "Aucune commande ne correspond"),
            };
            line(ui, why, rows.top());
        }
        let mut taken = None;
        ui.scope_builder(UiBuilder::new().max_rect(rows), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (nth, command) in found.iter().enumerate() {
                    let row = ui.allocate_space(vec2(rows.width(), ROW)).1;
                    if nth == self.at && moved {
                        ui.scroll_to_rect(row, None);
                    }
                    if ran(ui, set, nth, row, command, nth == self.at) {
                        taken = Some(nth);
                    }
                }
            });
        });
        taken
    }
}

/// One of the commands. Says whether it was pressed.
fn ran(ui: &Ui, set: &Setter, nth: usize, row: Rect, command: &str, at: bool) -> bool {
    let theme = set.theme;
    if at {
        ui.painter().rect_filled(row, RADIUS_SM, theme.active);
    }
    let pressed = press(ui, Id::unique("ran").with(nth), row, command, Look::Bare, theme);
    let ink = Theme::text(Face::Mono, 12.5, theme.foreground);
    let said = set.line(command.replace('\n', " "), ink, row.width() - 16.0);
    ui.painter().galley(pos2(row.left() + 8.0, row.center().y - said.size().y / 2.0), said, theme.foreground);
    pressed.clicked()
}

/// Asks the core what a shell ran before. The answer goes in the card, if it is still there.
fn asks(shells: &Shells, id: TerminalId) -> Order {
    let shells = shells.clone();
    Order::link(move |link| {
        let shells = shells.clone();
        link.ask::<History>(TerminalParams { id }, move |answer| {
            if let Some(shell) = shells.get(id)
                && let Some(recent) = &mut shell.look.lock().unwrap_or_else(PoisonError::into_inner).recent
            {
                recent.commands = Some(answer.map(|answer| answer.commands).unwrap_or_default());
            }
            crate::store::News::Done
        });
    })
}
