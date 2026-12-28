//! The font of the text and that of the code: each opens the list of what the computer has, every name in its own
//! face, and shows under it what it looks like.

use super::table;
use crate::{
    app::Order,
    ask::Ask,
    form::Form,
    menu,
    sheet::{Look, Setter, press, spinner},
    store::News,
    texts::{self, Text},
    theme::{Face, Family, OURS, OURS_CODE, SYSTEM, TEXT_BODY, TEXT_READING, Theme, icon},
    words::Words,
};
use egui::{FontFamily, FontId, Rect, Role, Sense, TextFormat, Ui, WidgetInfo, pos2, vec2};
use serde_json::Value;

const LINE: f32 = 34.0;
const WIDE: f32 = 320.0;
/// How many lines show at once.
const MOST: f32 = 12.0;

const SAMPLE: Text = Text(
    "The agent read four files, fixed the parser and ran 128 tests.",
    "L'agent a lu quatre fichiers, corrigé l'analyseur et lancé 128 tests.",
);
/// The letters that are taken for one another, side by side.
const CODE_SAMPLE: &str = "const rows = parse(file); // Il1 O0 rn";
const LACKS: Text = Text(
    "{} is not on this computer, or cannot be read: Boite uses its own font.",
    "{} n'est pas sur cet ordinateur, ou ne peut pas être lue\u{a0}: Boite garde sa police.",
);

/// One of the two.
struct Of {
    key: &'static str,
    nth: usize,
    /// What ours is called, and its face whatever is chosen.
    ours: (&'static str, &'static str),
    face: Face,
}

const TEXT: Of = Of { key: "window.look.font", nth: 0, ours: ("Inter", OURS), face: Face::Text };
const CODE: Of = Of { key: "window.look.mono", nth: 1, ours: ("Geist Mono", OURS_CODE), face: Face::Mono };

pub fn text(form: &mut Form, name: &str) {
    TEXT.show(form, name);
    TEXT.sample(form, form.view.set.words.say(SAMPLE), TEXT_READING);
}

pub fn code(form: &mut Form, name: &str) {
    CODE.show(form, name);
    CODE.sample(form, CODE_SAMPLE, TEXT_BODY);
}

impl Of {
    fn show(&self, form: &mut Form, name: &str) {
        let (set, store) = (form.view.set, form.view.store);
        let now = table::value(&form.view, self.key).as_str();
        let said = now.map_or(self.ours.0, |now| said(set.words, now));
        let lacks = store.fonts.lacks[self.nth] && now.is_some();
        let about = if lacks { set.words.fill(LACKS, said) } else { String::new() };
        let opened = form.opens_on(name, &about, said, self.face);
        let (age, orders, held) = (store.facts.age, &mut *form.orders, opened.has_focus());
        menu::under(&opened, |ui| {
            let listed = store.fonts.listed(age);
            let opens = menu::opens(ui, self.key);
            if opens && listed.is_none() {
                let fonts = store.fonts.clone();
                orders.push(Order::Ask(Ask::by("fonts", move |link| {
                    let fonts = fonts.clone();
                    link.aside(move || {
                        fonts.read(age);
                        News::Done
                    });
                })));
            }
            ui.set_width(WIDE);
            let Some(all) = listed else {
                let place = ui.allocate_response(vec2(WIDE, LINE), Sense::hover()).rect;
                return spinner(ui, place.center(), 6.0, set.theme.accent_text);
            };
            // Code is set in letters of one width.
            let all: Vec<_> = all.iter().filter(|one| self.nth == 0 || one.is_fixed).collect();
            if let Some(chosen) = self.list(ui, set, &all, now, held) {
                orders.push(Order::Set(self.key, chosen));
                ui.close();
            }
        });
    }

    /// Ours, then those of the computer. Gives the one that is chosen.
    fn list(&self, ui: &mut Ui, set: &Setter, all: &[&Family], now: Option<&str>, held: bool) -> Option<Value> {
        // Nor what the system writes the other in.
        let others = || all.iter().filter(|one| one.name != self.ours.0 && one.name != SYSTEM[1 - self.nth]);
        let at = now.and_then(|now| others().position(|one| one.name == now)).map_or(0, |nth| nth + 1);
        let lines = others().count() + 1;
        // It opens at the one in use, once what it holds is there.
        let begins = menu::opens(ui, (self.key, "list"));
        let mut area = menu::tall(ui, LINE * MOST.min(lines as f32));
        if begins {
            area = area.vertical_scroll_offset((at as f32 - MOST / 2.0).max(0.0) * LINE);
        }
        let mut chosen = None;
        area.show_rows(ui, LINE, lines, |ui, seen| {
            for nth in seen {
                let one = nth.checked_sub(1).and_then(|nth| others().nth(nth));
                let (name, face) = one.map_or_else(
                    || (self.ours.0, FontFamily::Name(self.ours.1.into())),
                    |one| (said(set.words, &one.name), one.face()),
                );
                let line = line(ui, set, name, face, nth == at);
                if begins && held && nth == at {
                    line.request_focus();
                }
                if line.clicked() {
                    chosen = Some(one.map_or(Value::Null, |one| one.name.clone().into()));
                }
            }
        });
        chosen
    }

    fn sample(&self, form: &mut Form, text: &str, size: f32) {
        let set = form.view.set;
        let said = set.text(text, Theme::text(self.face, size, set.theme.muted), form.wide());
        let room = form.more(said.size().y + 14.0);
        form.ui.painter().galley(room.min, said, set.theme.muted);
    }
}

/// What a font is called.
fn said<'a>(words: &Words, name: &'a str) -> &'a str {
    if SYSTEM.contains(&name) { words.say(texts::SYSTEM) } else { name }
}

/// A font by its name, in its own face.
fn line(ui: &mut Ui, set: &Setter, name: &str, face: FontFamily, on: bool) -> egui::Response {
    let theme = set.theme;
    let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(("font", name)), place, name, Look::Bare, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    // The arrows go to a line that is drawn: the ones beside it are.
    if pressed.gained_focus() {
        ui.scroll_to_rect(place.expand2(vec2(0.0, LINE)), None);
    }
    let format = TextFormat {
        font_id: FontId::new(TEXT_BODY, face),
        color: theme.foreground,
        line_height: Some(TEXT_BODY * 1.5),
        ..TextFormat::default()
    };
    let said = set.line(name, format, place.width() - 50.0);
    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - said.size().y / 2.0), said, theme.foreground);
    if on {
        let mark = set.icon(icon::CHECK, 16.0, theme.muted);
        let place = Rect::from_center_size(place.right_center() - vec2(20.0, 0.0), mark.size());
        ui.painter().galley(place.min, mark, theme.muted);
    }
    pressed
}
