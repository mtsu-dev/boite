//! How large a page is and how it shows: a size of its own, the colours it is asked for, and how close it is seen.

use super::{Browser, Deed};
use crate::{
    app::{Order, View},
    form::{button, button_wide},
    menu,
    panel::{
        file::{FIT, percent},
        page::field,
    },
    sheet::Look,
    texts::{APPLY, TURNS, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::browser::{Action, ColorScheme, Gesture, Orientation, Preset, Sizing};
use egui::{Id, Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Ui, vec2};
use std::ops::RangeInclusive;

const DISPLAY: Text = Text("Size and look of the page", "Taille et aspect de la page");
const RESOLUTION: Text = Text("Page resolution: {}", "Résolution de la page\u{a0}: {}");
const SHARED: Text =
    Text("Resolution also changes the page the agent sees.", "La résolution change aussi la page que voit l'agent.");
const HELD: Text = Text(
    "The live view is paused: resume it to change the page size.",
    "La vue en direct est en pause\u{a0}: reprenez-la pour changer la taille de la page.",
);
const THIS_SCREEN: Text = Text("Fit this screen", "Adapter à cet écran");
const NO_SIZE: Text = Text("Restore the browser window's size", "Revenir à la taille de la fenêtre du navigateur");
const DESKTOP: Text = Text("Desktop", "Ordinateur");
const NOTEBOOK: Text = Text("Laptop", "Portable");
const WIDTH: Text = Text("Width", "Largeur");
const HEIGHT: Text = Text("Height", "Hauteur");
const RANGE: Text = Text("Width and height: {} to {} pixels.", "Largeur et hauteur\u{a0}: de {} à {} pixels.");
const SIDES: RangeInclusive<u32> = 240..=3840;
const PRESETS: [(Preset, Text); 8] = [
    (Preset::Desktop, DESKTOP),
    (Preset::Laptop, NOTEBOOK),
    (Preset::IphoneSe, Text("iPhone SE", "iPhone SE")),
    (Preset::Iphone15Pro, Text("iPhone 15 Pro", "iPhone 15 Pro")),
    (Preset::Pixel8, Text("Pixel 8", "Pixel 8")),
    (Preset::GalaxyS24, Text("Galaxy S24", "Galaxy S24")),
    (Preset::IpadMini, Text("iPad mini", "iPad mini")),
    (Preset::IpadPro11, Text("iPad Pro 11", "iPad Pro 11")),
];
const ZOOM: Text = Text("Zoom of the page: {}", "Zoom de la page\u{a0}: {}");
const ZOOMS: [f32; 3] = [1.0, 1.5, 2.0];
const COLOURS: Text = Text("Colors of the page", "Couleurs de la page");
const SCHEMES: [(ColorScheme, Text); 3] = [
    (ColorScheme::System, Text("Follow system appearance", "Apparence du système")),
    (ColorScheme::Light, Text("Light page", "Page claire")),
    (ColorScheme::Dark, Text("Dark page", "Page sombre")),
];

impl Browser {
    /// The button at `at` and what it opens. `room` is where the page shows.
    pub(super) fn display(&mut self, ui: &mut Ui, view: &View, (at, room): (Pos2, Rect), orders: &mut Vec<Order>) {
        let name = view.set.words.say(DISPLAY);
        let opens = menu::small(ui, view.set, Id::unique("page display"), at, icon::MONITOR, name);
        stays(&opens, |ui| {
            if self.paused {
                caption(ui, view, view.set.words.say(HELD));
            } else {
                self.sizes(ui, view, room, orders);
            }
            menu::rule(ui, view.set);
            self.zooms(ui, view);
            self.schemes(ui, view, orders);
        });
    }

    fn sizes(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let Some(frame) = &self.frame else { return };
        let (now, sizing) = ((frame.width, frame.height), frame.sizing);
        let by = |(width, height): (u32, u32)| format!("{width} \u{d7} {height}");
        menu::head(ui, set, &words.fill(RESOLUTION, by(now)));
        let mut asks = None;
        if menu::choice(ui, set, sizing == Sizing::Fit, words.say(THIS_SCREEN), None) {
            let (width, height) = (room.width() as u32, room.height() as u32);
            asks = Some(Deed::Did(Gesture::Viewport { width, height, fit: Some(true), follow: None }));
        }
        let pinned = sizing == Sizing::Pinned;
        let turned = (now.1, now.0);
        let known = PRESETS.iter().find(|(preset, _)| pinned && [now, turned].contains(&preset.size(None)));
        for (preset, name) in PRESETS {
            let on = known.is_some_and(|(known, _)| *known == preset);
            let name = format!("{} · {}", words.say(name), by(preset.size(None)));
            if menu::choice(ui, set, on, &name, None) {
                asks = Some(Deed::Set(Action::Preset { preset, orientation: None }));
            }
        }
        if menu::item(ui, set, icon::TURN, words.say(TURNS)) {
            asks = Some(Deed::Set(match known {
                Some((preset, _)) => {
                    let lies = now.0 > now.1;
                    let to = if lies { Orientation::Portrait } else { Orientation::Landscape };
                    Action::Preset { preset: *preset, orientation: Some(to) }
                }
                None => Action::Resize { width: turned.0, height: turned.1 },
            }));
        }
        if pinned && menu::item(ui, set, icon::AGAIN, words.say(NO_SIZE)) {
            asks = Some(Deed::Did(Gesture::ResetViewport));
        }
        asks = asks.or_else(|| self.written(ui, view));
        caption(ui, view, words.say(SHARED));
        if let Some(deed) = asks {
            // It is where the page is that says whether the panel gives it its size again.
            self.fits = None;
            self.does(deed, orders);
        }
    }

    /// Two fields for any other size.
    fn written(&mut self, ui: &mut Ui, view: &View) -> Option<Deed> {
        let (set, words) = (view.set, view.set.words);
        let place = ui.allocate_response(vec2(ui.min_rect().width().max(360.0), 44.0), Sense::hover()).rect;
        let place = place.shrink2(vec2(10.0, 5.0));
        let end = button_wide(set, words.say(APPLY));
        let wide = (place.width() - end - 16.0) / 2.0;
        let mut entered = false;
        for ((nth, text), (mark, name)) in
            self.size.iter_mut().enumerate().zip([(icon::COLUMNS, WIDTH), (icon::ROWS, HEIGHT)])
        {
            let left = place.left() + nth as f32 * (wide + 8.0);
            let place = Rect::from_min_size(egui::pos2(left, place.top()), vec2(wide, place.height()));
            entered |= field(ui, set, place, (mark, words.say(name)), text);
        }
        let size = self.size.each_ref().map(|side| side.trim().parse().ok().filter(|side| SIDES.contains(side)));
        let written = self.size.iter().all(|side| !side.trim().is_empty());
        let ground = place.with_min_x(place.right() - end);
        let ready = matches!(size, [Some(_), Some(_)]);
        let pressed = ui.add_enabled_ui(ready, |ui| button(ui, set, ground, ("size", words.say(APPLY)), Look::Outline));
        if written && !ready {
            let range = words.say(RANGE).replacen("{}", &SIDES.start().to_string(), 1);
            caption(ui, view, &range.replacen("{}", &SIDES.end().to_string(), 1));
        }
        let [Some(width), Some(height)] = size else { return None };
        (entered || pressed.inner).then_some(Deed::Set(Action::Resize { width, height }))
    }

    fn zooms(&mut self, ui: &mut Ui, view: &View) {
        let (set, words) = (view.set, view.set.words);
        let shows = |zoom: Option<f32>| zoom.map_or_else(|| words.say(FIT).into(), |zoom| percent(words, zoom));
        let line = menu::more(ui, set, icon::ZOOM_IN, &words.fill(ZOOM, shows(self.zoom)));
        menu::further(ui, set, &line, |ui| {
            for scale in [None].into_iter().chain(ZOOMS.map(Some)) {
                if menu::choice(ui, set, scale == self.zoom, &shows(scale), None) {
                    ui.close();
                    (self.zoom, self.middle.1) = (scale, true);
                }
            }
        });
    }

    fn schemes(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let Some(tab) = self.watched().map(|tab| tab.tab_id.clone()) else { return };
        let line = menu::more(ui, set, icon::MOON, words.say(COLOURS));
        let now = self.scheme.as_ref().filter(|(of, _)| *of == tab).map(|(_, scheme)| *scheme).unwrap_or_default();
        menu::further(ui, set, &line, |ui| {
            for (color_scheme, name) in SCHEMES {
                if menu::choice(ui, set, color_scheme == now, words.say(name), None) {
                    ui.close();
                    self.scheme = Some((tab.clone(), color_scheme));
                    self.does(Deed::Set(Action::Appearance { color_scheme }), orders);
                }
            }
        });
    }
}

/// A menu that stays while a person writes in it.
pub fn stays(pressed: &Response, inside: impl FnOnce(&mut Ui)) {
    menu::fixed(Popup::menu(pressed), pressed)
        .gap(6.0)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(inside);
}

/// What there is to know, under the lines of a menu.
pub fn caption(ui: &mut Ui, view: &View, said: &str) {
    let (ink, name) = (view.set.theme.muted, said);
    let said = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), 300.0);
    let place = ui.allocate_response(said.size() + vec2(24.0, 10.0), Sense::hover());
    menu::says(&place, name);
    ui.painter().galley(place.rect.min + vec2(12.0, 5.0), said, ink);
}
