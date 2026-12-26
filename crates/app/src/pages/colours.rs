//! The colours: the palettes by their pictures, a conversation in small in the one that is pointed at, and each colour of
//! the one in use for who wants others.

mod picker;
mod preview;

use super::table;
use crate::{
    app::Order,
    form::{self, Form},
    kept::Looks,
    sheet::{Look, press},
    texts::{Text, UNDO},
    theme::{
        Face, TEXT_META, Theme, icon,
        mix::{self, READABLE},
        palettes::{Colours, PALETTES, Role},
    },
};
use egui::{Id, Painter, Rect, Role as Kind, Stroke, StrokeKind, WidgetInfo, pos2, vec2};
use serde::Deserialize;

pub const OWN: Text = Text("Original", "Origine");
const CUSTOM: Text = Text("Custom", "Personnalisée");
const ALL: Text = Text("All themes", "Tous les thèmes");
const RESET: Text = Text("Reset", "Réinitialiser");
const CUSTOMIZE: Text = Text("Customize colors", "Personnaliser les couleurs");
const LOW: Text = Text("Low text contrast {}:1", "Contraste faible du texte {}:1");
const CONTRAST: Text = Text(
    "The lowest text contrast across the background, frame and panels. The target is 4.5:1.",
    "Le contraste le plus faible du texte sur le fond, le cadre et les panneaux. La cible est de 4,5:1.",
);
const IMPROVE: Text = Text("Improve contrast", "Améliorer le contraste");
const ROLES: [Text; 5] = [
    Text("Background", "Fond"),
    Text("Sidebar and frame", "Barre latérale et cadre"),
    Text("Panels and messages", "Panneaux et messages"),
    Text("Text", "Texte"),
    Text("Accent", "Accent"),
];
const ACCENTS: [Text; 7] = [
    Text("Blue", "Bleu"),
    Text("Violet", "Violet"),
    Text("Rose", "Rose"),
    Text("Orange", "Orange"),
    Text("Amber", "Ambre"),
    Text("Green", "Vert"),
    Text("Teal", "Turquoise"),
];
/// How many palettes show before a person asks for all of them.
const FRONT: usize = 4;
/// How tall the line of a role is.
const ROLE: f32 = 50.0;

/// What a person unfolded here, and what they can take back.
#[derive(Clone, Default)]
struct Hand {
    all: bool,
    customizes: bool,
    role: Option<Role>,
    /// By night, or by day: another one has nothing to take back.
    dark: bool,
    /// What it was before the last change, and the role that is being changed.
    before: Option<Chosen>,
    changes: Option<Role>,
    /// The hue of the picker, which a grey has none of.
    hue: f32,
}

/// The colours that a person chose, or those of Boite with this accent.
#[derive(Clone, Copy, PartialEq)]
struct Chosen {
    colours: Option<Colours>,
    accent: usize,
}

impl Chosen {
    fn whole(&self, dark: bool) -> Colours {
        self.colours.unwrap_or_else(|| Colours::own(dark, self.accent))
    }

    /// Which of the tiles it is: 0 is Boite's own.
    fn tile(&self, dark: bool) -> Option<usize> {
        let Some(colours) = self.colours else { return Some(0) };
        PALETTES.iter().position(|palette| palette.colours(dark) == colours).map(|at| at + 1)
    }

    /// What changes is all that is said: a colour that is dragged says so at each frame.
    fn put(self, form: &mut Form, dark: bool, from: Self) {
        let key = if dark { "window.look.dark" } else { "window.look.light" };
        if self.colours != from.colours {
            let colours = serde_json::to_value(self.colours).unwrap_or_default();
            form.orders.push(Order::Set(key, colours));
        }
        if self.accent != from.accent {
            form.orders.push(Order::Set("window.look.accent", self.accent.into()));
        }
    }
}

fn name(tile: usize) -> Text {
    tile.checked_sub(1).map_or(OWN, |at| PALETTES[at].name)
}

pub fn show(form: &mut Form, title: &'static str) {
    let id = Id::unique("colours");
    let looks = Looks::deserialize(table::value(&form.view, "window.look")).unwrap_or_default();
    let dark = form.view.set.theme.is_dark();
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    if hand.dark != dark {
        hand = Hand { dark, all: hand.all, customizes: hand.customizes, role: hand.role, ..Hand::default() };
    }
    let now = Chosen { colours: if dark { looks.dark } else { looks.light }, accent: looks.accent };
    heading(form, title, &mut hand, now);
    let pointed = tiles(form, &mut hand, now, looks.dark);
    let on = now.tile(dark);
    let tried = pointed.filter(|tile| Some(*tile) != on);
    let words = form.view.set.words;
    let called = words.say(tried.or(on).map_or(CUSTOM, name));
    let shown = tried.map_or(now.colours, |tile| tile.checked_sub(1).map(|at| PALETTES[at].colours(dark)));
    preview::show(form, &Theme::chosen(shown, dark, now.accent), called, tried.is_some());
    if hand.customizes {
        customize(form, &mut hand, now);
    }
    contrast(form, &mut hand, now);
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// Changes the colours, and keeps what they were for who wants them back.
fn change(form: &mut Form, hand: &mut Hand, (from, to): (Chosen, Chosen)) {
    (hand.before, hand.changes) = (Some(from), None);
    to.put(form, hand.dark, from);
}

/// The name of it all, and what can be done with it at the end of the line.
fn heading(form: &mut Form, title: &str, hand: &mut Hand, now: Chosen) {
    let rect = form.line(title, "", 0.0);
    let words = form.view.set.words;
    let mut right = rect.right();
    let customize = form.end(&mut right, rect.center().y, (Some(icon::SLIDERS), words.say(CUSTOMIZE)), Look::Bare);
    form.ui.ctx().accesskit_node_builder(customize.id, |node| node.set_expanded(hand.customizes));
    if customize.clicked() {
        hand.customizes = !hand.customizes;
    }
    if now.colours.is_some()
        && form.end(&mut right, rect.center().y, (Some(icon::AGAIN), words.say(RESET)), Look::Bare).clicked()
    {
        change(form, hand, (now, Chosen { colours: None, ..now }));
    }
    if let Some(before) = hand.before.filter(|before| *before != now)
        && form.end(&mut right, rect.center().y, (None, words.say(UNDO)), Look::Bare).clicked()
    {
        change(form, hand, (now, before));
    }
}

/// The palettes as pictures: the one in use and a few others, then all of them. Gives the one that is pointed at.
fn tiles(form: &mut Form, hand: &mut Hand, now: Chosen, night: Option<Colours>) -> Option<usize> {
    const GAP: f32 = 8.0;
    let (words, on) = (form.view.set.words, now.tile(hand.dark));
    let count = PALETTES.len() + 1;
    let others = (0..count).filter(|tile| Some(*tile) != on).take(FRONT - usize::from(on.is_some()));
    let others: Vec<_> = others.collect();
    let front: Vec<_> = (0..count).filter(|tile| hand.all || Some(*tile) == on || others.contains(tile)).collect();
    let all = front.len() + usize::from(!hand.all);
    let across = (((form.wide() + GAP) / (88.0 + GAP)) as usize).clamp(1, all);
    let wide = (form.wide() - GAP * (across - 1) as f32) / across as f32;
    let tall = (wide - 8.0) / 1.8 + 34.0;
    let rows = all.div_ceil(across);
    let room = form.more(rows as f32 * (tall + GAP) + 4.0);
    let place = |nth: usize| {
        let at = vec2((nth % across) as f32 * (wide + GAP), (nth / across) as f32 * (tall + GAP));
        Rect::from_min_size(room.min + at, vec2(wide, tall))
    };
    let mut pointed = None;
    for (nth, tile) in front.iter().copied().enumerate() {
        let colours = tile.checked_sub(1).map(|at| PALETTES[at].colours(hand.dark));
        let theme = Theme::chosen(colours, hand.dark, now.accent);
        let pressed = framed(form, place(nth), words.say(name(tile)), Some(tile) == on, |painter, picture| {
            preview::tile(painter, picture, &theme);
        });
        if pressed.hovered() || pressed.has_focus() {
            pointed = Some(tile);
        }
        if pressed.clicked() && Some(tile) != on {
            if tile.checked_sub(1).is_some_and(|at| PALETTES[at].is_only_dark()) && !hand.dark {
                // It is one of the night: the window goes dark with it.
                form.orders.push(Order::Set("window.look.theme", "dark".into()));
                hand.dark = true;
                change(form, hand, (Chosen { colours: night, ..now }, Chosen { colours, ..now }));
            } else {
                change(form, hand, (now, Chosen { colours, ..now }));
            }
        }
    }
    if !hand.all {
        let theme = form.view.set.theme;
        let mark = form.view.set.icon(icon::GRID, 16.0, theme.muted);
        let pressed = framed(form, place(front.len()), words.say(ALL), false, |painter, picture| {
            painter.rect_stroke(picture, 6, Theme::hairline(theme.border), StrokeKind::Inside);
            painter.galley(picture.center() - mark.size() / 2.0, mark, theme.muted);
        });
        hand.all = pressed.clicked();
    }
    pointed
}

/// A picture with its name under it, ringed and checked when it is the one in use.
fn framed(form: &mut Form, place: Rect, name: &str, on: bool, draw: impl FnOnce(&Painter, Rect)) -> egui::Response {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let pressed = press(form.ui, form.ui.scope_id().with(("palette", name)), place, name, Look::Bare, theme);
    pressed.widget_info(|| WidgetInfo::selected(Kind::Button, true, on, name));
    let picture = Rect::from_min_size(place.min + vec2(4.0, 4.0), vec2(place.width() - 8.0, place.height() - 34.0));
    let painter = form.ui.painter();
    draw(painter, picture);
    let ring = if on { theme.accent } else { theme.muted };
    if on || pressed.hovered() || pressed.has_focus() {
        painter.rect_stroke(picture, 6, Stroke::new(2.0, ring), StrokeKind::Outside);
    }
    if on {
        let at = place.right_top() + vec2(-8.0, 8.0);
        painter.circle_filled(at, 11.0, theme.card);
        painter.circle_filled(at, 9.0, theme.foreground);
        let check = set.icon(icon::CHECK, 12.0, theme.background);
        painter.galley(at - check.size() / 2.0, check, theme.background);
    }
    let ink = if on || pressed.hovered() { theme.foreground } else { theme.muted };
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, ink), place.width());
    painter.galley(pos2(place.center().x - said.size().x / 2.0, picture.bottom() + 6.0), said, ink);
    pressed
}

/// The colours one by one: what each is for on the left, and the picker of the one that is chosen on the right.
fn customize(form: &mut Form, hand: &mut Hand, now: Chosen) {
    let colours = now.whole(hand.dark);
    let words = form.view.set.words;
    let room = form.more(ROLES.len() as f32 * (ROLE + 5.0) + 62.0);
    let left = room.with_max_x(room.left() + room.width() * 0.32);
    let on = hand.role.unwrap_or(Role::Accent);
    for (nth, role) in Role::ALL.into_iter().enumerate() {
        let place =
            Rect::from_min_size(left.min + vec2(0.0, nth as f32 * (ROLE + 5.0) + 8.0), vec2(left.width(), ROLE));
        if role_line(form, place, words.say(ROLES[nth]), colours.of(role), role == on) && role != on {
            (hand.role, hand.changes) = (Some(role), None);
        }
    }
    let first = pos2(left.left() + 21.0, room.bottom() - 28.0);
    for (nth, name) in ACCENTS.into_iter().enumerate() {
        if swatch(form, first + vec2(nth as f32 * 30.0, 0.0), words.say(name), nth, colours.of(Role::Accent)) {
            let accent = mix::number(Theme::plain(true, nth).accent);
            let colours = now.colours.map(|colours| colours.with(Role::Accent, accent));
            change(form, hand, (now, Chosen { colours, accent: nth }));
        }
    }
    let right = Rect::from_min_max(pos2(left.right() + 24.0, room.top() + 8.0), room.max);
    let picked = picker::show(form, right, words.say(ROLES[on as usize]), colours.of(on), &mut hand.hue);
    if let Some(colour) = picked.filter(|colour| *colour != colours.of(on)) {
        // All that is changed of one colour is taken back at once.
        if hand.changes != Some(on) {
            (hand.before, hand.changes) = (Some(now), Some(on));
        }
        Chosen { colours: Some(colours.with(on, colour)), ..now }.put(form, hand.dark, now);
    }
}

fn role_line(form: &mut Form, place: Rect, name: &str, colour: u32, on: bool) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let look = if on { Look::Outline } else { Look::Bare };
    let value = mix::written(colour);
    let pressed =
        press(form.ui, form.ui.scope_id().with(("role", name)), place, &format!("{name}, {value}"), look, theme);
    pressed.widget_info(|| WidgetInfo::selected(Kind::Button, true, on, format!("{name}, {value}")));
    let painter = form.ui.painter();
    let dot = Rect::from_center_size(place.left_center() + vec2(23.0, 0.0), vec2(26.0, 26.0));
    painter.rect(dot, 6, mix::rgb(colour), Theme::hairline(theme.edge), StrokeKind::Inside);
    let wide = place.width() - 66.0;
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), wide);
    let value = set.line(value, Theme::text(Face::Text, 12.0, theme.muted), wide);
    let at = place.left_center() + vec2(46.0, -(name.size().y + value.size().y) / 2.0);
    painter.galley(at + vec2(0.0, name.size().y), value, theme.muted);
    painter.galley(at, name, theme.foreground);
    if on {
        painter.circle_filled(place.right_center() - vec2(13.0, 0.0), 2.5, theme.foreground);
    }
    pressed.clicked()
}

/// One of the accents that are ready. Says whether it was chosen.
fn swatch(form: &mut Form, center: egui::Pos2, name: &str, nth: usize, now: u32) -> bool {
    let theme = form.view.set.theme;
    let accent = Theme::plain(true, nth).accent;
    let place = Rect::from_center_size(center, vec2(26.0, 26.0));
    let pressed = press(form.ui, form.ui.scope_id().with(("accent", nth)), place, name, Look::Drawn, theme);
    let on = mix::number(accent) == now;
    pressed.widget_info(|| WidgetInfo::selected(Kind::RadioButton, true, on, name));
    form.ui.painter().circle_filled(center, 9.0, accent);
    if on {
        form.ui.painter().circle_stroke(center, 12.0, Stroke::new(2.0, theme.foreground));
    }
    pressed.on_hover_text(name).clicked() && !on
}

/// Says that the text is hard to read on what a person chose, and mends it.
fn contrast(form: &mut Form, hand: &mut Hand, now: Chosen) {
    let Some(colours) = now.colours.filter(|colours| colours.contrast() < READABLE) else { return };
    let words = form.view.set.words;
    let ratio = format!("{:.1}", colours.contrast());
    let ratio = if words.french { ratio.replace('.', ",") } else { ratio };
    form.about(words.say(CONTRAST));
    if form.button(&words.fill(LOW, ratio), "", words.say(IMPROVE), Look::Outline) {
        change(form, hand, (now, Chosen { colours: Some(colours.readable()), ..now }));
    }
}
