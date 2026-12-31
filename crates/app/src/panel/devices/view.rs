//! The screen of a device under the names of those that are open, over its buttons.

use super::{Deed, Devices, SHOWS, acts::Todo, picker::ADD, touch::screen};
use crate::{
    app::{Order, View},
    menu, outside,
    panel::{
        Wish,
        browser::paused,
        cover::{COVERED, COVERS, cover, note},
    },
    pictures,
    sheet::{Look, icon_button, press, spinner, taken},
    texts::{CLOSE_NAMED, PAUSE, PICTURE, RESUME, RETURN, SAVED_IN, TURNS, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::mobiles::{Act, Key, Readiness, Shown};
use egui::{
    Align2, Color32, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, TextureOptions, Ui, Vec2, WidgetInfo,
    emath::GuiRounding, pos2, vec2,
};

const COVER: Text = Text("This agent controls a device on {}", "Cet agent contrôle un appareil sur {}");
const STARTS: Text = Text("Starting {}. This can take a minute.", "Démarrage de {}. Cela peut prendre une minute.");
const FAILED: Text = Text("{} did not start", "{} n'a pas démarré");
const VIEW_ONLY: Text = Text(
    "View only. The agent drives iOS Simulators with xcrun simctl.",
    "Lecture seule. L'agent pilote les simulateurs iOS avec xcrun simctl.",
);
const HOME: Text = Text("Home screen", "Écran d'accueil");
const RECENTS: Text = Text("Recent apps", "Applications récentes");
const LOCK: Text = Text("Power button", "Bouton d'alimentation");
const SHOOT: Text = Text("Save a screenshot", "Enregistrer une capture d'écran");
const OFF: Text = Text("Power off", "Éteindre");
const HINT: Text = Text(
    "Click the screen, then type. Drag to swipe, scroll with the wheel, Esc goes back. Paste types your clipboard, Ctrl+C copies what is selected on the device.",
    "Cliquez sur l'écran, puis écrivez. Glissez pour balayer, défilez à la molette, Échap revient en arrière. Coller écrit votre presse-papiers, Ctrl+C copie ce qui est sélectionné sur l'appareil.",
);

const STRIP: f32 = 38.0;
/// The buttons under a screen.
const KEYS: f32 = 42.0;
const EDGE: f32 = 8.0;

impl Devices {
    pub(super) fn screen(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (whole, words) = (ui.max_rect(), view.set.words);
        let Some(one) = self.watched().cloned() else { return };
        self.strip(ui, view, whole.with_max_y(whole.top() + STRIP), &one, orders);
        let under = whole.with_min_y(whole.top() + STRIP);
        ui.painter().hline(under.x_range(), under.top(), Theme::hairline(view.set.theme.border));
        let problem = self.problem.as_ref().map(|why| why.say(words)).or(self.stale.as_deref());
        let hint = crate::chords::here(words.say(if one.input { HINT } else { VIEW_ONLY }));
        let (said, ink) = problem.map_or((&*hint, view.set.theme.muted), |problem| (problem, view.set.theme.danger));
        let text = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), under.width() - 28.0);
        let said = said.to_owned();
        let room = under.with_max_y(under.bottom() - KEYS - text.size().y - 10.0);
        match one.state {
            Readiness::Booting => {
                let place = Self::says(ui, view, room, &words.fill(STARTS, &one.name), view.set.theme.muted);
                return spinner(ui, place - vec2(0.0, 22.0), 6.0, view.set.theme.accent_text);
            }
            Readiness::Failed => {
                let why = one.error.as_ref().map(|why| format!("\n{}", words.kept(why))).unwrap_or_default();
                let said = words.fill(FAILED, &one.name) + &why;
                Self::says(ui, view, room, &said, view.set.theme.danger);
                return;
            }
            Readiness::Ready => {}
        }
        if self.seen != Some(true) {
            let title = words.fill(COVER, &view.store.machine);
            let said = (icon::PHONE, [&*title, &one.name, words.say(COVERED)]);
            let shows = Order::Panel(Wish::Flip(SHOWS.into()));
            return cover(ui, view.set, ("devices cover", under), said, shows, orders);
        }
        self.picture(ui, view, &one, room, orders);
        let told = Rect::from_min_size(room.left_bottom() + vec2(14.0, KEYS), text.size());
        let held = ui.interact(told, Id::unique("device told"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        ui.painter().galley(told.min, text, ink);
        self.foot(ui, view, &one, under.with_min_y(room.bottom()), orders);
        if let Some(path) = &self.saved {
            let said = words.fill(SAVED_IN, outside::told(path));
            if note(ui, view, room, &said, Some(path.clone()), orders).0 {
                self.saved = None;
            }
        }
    }

    /// Something in the middle of the room. Says where it begins.
    fn says(ui: &Ui, view: &View, room: Rect, said: &str, ink: Color32) -> Pos2 {
        let text = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), (room.width() - 40.0).min(420.0));
        let place = Align2::CENTER_CENTER.align_size_within_rect(text.size(), room);
        let held = ui.interact(place, Id::unique("device says"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
        ui.painter().galley(place.min, text, ink);
        place.center_top()
    }

    /// Those that are open, one more, and what stops the pictures.
    fn strip(&mut self, ui: &Ui, view: &View, place: Rect, on: &Shown, orders: &mut Vec<Order>) {
        let (set, words, theme, middle) = (view.set, view.set.words, view.set.theme, place.center().y);
        let mut right = place.right() - 8.0;
        if self.seen == Some(true) && on.state == Readiness::Ready {
            let at = |end: f32| pos2(right - end, middle);
            if menu::small(ui, set, Id::unique("cover devices"), at(18.0), icon::EYE_OFF, words.say(COVERS)).clicked() {
                self.does(Deed::Watch(false), orders);
            }
            let (mark, name) = if self.paused { (icon::PLAY, RESUME) } else { (icon::PAUSE, PAUSE) };
            let pressed = menu::small(ui, set, Id::unique("pause devices"), at(50.0), mark, words.say(name));
            if taken(ui, &pressed, mark) {
                self.does(Deed::Pause(!self.paused), orders);
            }
            right -= 70.0;
        }
        let all = self.sessions().to_vec();
        let left = place.left() + 8.0;
        let wide = ((right - left - 36.0) / all.len() as f32).clamp(40.0, 200.0);
        for (nth, one) in all.iter().enumerate() {
            let ground = Rect::from_min_size(pos2(left + nth as f32 * wide, place.top() + 4.0), vec2(wide - 2.0, 30.0));
            let id = Id::unique(("device", one.device_id.as_str()));
            let is_on = one.device_id == on.device_id;
            let pressed = press(ui, id, ground, &one.name, Look::Bare, theme).on_hover_text(&one.name);
            pressed.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_on, &one.name));
            if is_on {
                ui.painter().rect_filled(ground, RADIUS_MD, theme.active);
            }
            let ink = match one.state {
                Readiness::Booting => theme.faint,
                Readiness::Ready => theme.success,
                Readiness::Failed => theme.danger,
            };
            ui.painter().circle_filled(ground.left_center() + vec2(13.0, 0.0), 3.5, ink);
            let ink = if is_on { theme.foreground } else { theme.muted };
            let label = set.line(&*one.name, Theme::text(Face::Text, TEXT_META, ink), (wide - 54.0).max(0.0));
            ui.painter().galley(ground.left_center() + vec2(24.0, -label.size().y / 2.0), label, ink);
            let cross = Rect::from_center_size(ground.right_center() - vec2(14.0, 0.0), Vec2::splat(20.0));
            let closing = words.fill(CLOSE_NAMED, &one.name);
            let closes = press(ui, id.with("close"), cross, &closing, Look::Bare, theme).on_hover_text(&closing);
            let mark = set.icon(icon::CLOSE, 12.0, theme.muted);
            ui.painter().galley(cross.center() - mark.size() / 2.0, mark, theme.muted);
            if closes.clicked() {
                self.does(Deed::Close(one.device_id.clone(), false), orders);
            } else if pressed.clicked() {
                self.does(Deed::Look(one.device_id.clone()), orders);
            }
        }
        let plus = pos2(left + wide * all.len() as f32 + 18.0, middle);
        if menu::small(ui, set, Id::unique("one more device"), plus, icon::PLUS, words.say(ADD)).clicked() {
            self.does(Deed::Pick(true), orders);
        }
    }

    fn picture(&mut self, ui: &Ui, view: &View, one: &Shown, room: Rect, orders: &mut Vec<Order>) {
        if let Some(image) = self.came.take() {
            match &mut self.shown {
                Some(shown) => pictures::over(shown, image),
                None => self.shown = Some(ui.ctx().load_texture("device", image, TextureOptions::LINEAR)),
            }
        }
        let room = room.shrink(EDGE);
        let size = self.frame.as_ref().map(|(_, size)| *size);
        let place =
            size.map(|size| Align2::CENTER_CENTER.align_size_within_rect(size * (room.size() / size).min_elem(), room));
        // Pixel for pixel, or its letters blur.
        let scale = ui.ctx().pixels_per_point();
        let place = place.map(|place| place.round_to_pixels(scale));
        self.widens((place.unwrap_or(room).width() * scale).round() as u32);
        if self.wants() {
            self.does(Deed::Next, orders);
        }
        let (Some(shown), Some(place), Some(size)) = (&self.shown, place, size) else {
            match &self.stale {
                Some(problem) => drop(Self::says(ui, view, room, problem, view.set.theme.danger)),
                None => spinner(ui, room.center(), 5.0, view.set.theme.accent_text),
            }
            return;
        };
        let is_old = self.stale.is_some() || self.paused;
        let light = if is_old { Color32::from_gray(140) } else { Color32::WHITE };
        ui.painter().image(shown.id(), place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), light);
        ui.painter().rect_stroke(place, 0, Theme::hairline(view.set.theme.border), StrokeKind::Outside);
        let touches = one.input && !self.paused;
        let sense = if touches { Sense::click_and_drag() } else { Sense::hover() };
        let held = ui.interact(place, screen(), sense);
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, view.set.words.fill(PICTURE, &one.name)));
        if self.paused {
            return paused(ui, view.set, place);
        }
        if !touches {
            return;
        }
        if held.has_focus() {
            ui.painter().rect_stroke(place, 0, Stroke::new(2.0, view.set.theme.accent), StrokeKind::Outside);
        }
        for todo in self.touch.does(ui, &held, place, size) {
            self.does(Deed::Do(todo), orders);
        }
    }

    /// The buttons of the device, a picture of it, and what turns it off.
    fn foot(&mut self, ui: &Ui, view: &View, one: &Shown, foot: Rect, orders: &mut Vec<Order>) {
        let (set, words, middle) = (view.set, view.set.words, foot.top() + 20.0);
        let keys = [
            (icon::CHEVRON_LEFT, RETURN, Key::Back),
            (icon::CIRCLE, HOME, Key::Home),
            (icon::SQUARE, RECENTS, Key::Recents),
            (icon::TURN, TURNS, Key::Rotate),
            (icon::LOCK, LOCK, Key::Power),
        ];
        for (nth, (mark, name, key)) in keys.into_iter().enumerate().filter(|_| one.input) {
            let at = pos2(foot.left() + 24.0 + nth as f32 * 34.0, middle);
            if icon_button(ui, set, at, mark, 15.0, words.say(name), !self.paused) {
                self.does(Deed::Do(Todo::Act(Act::Key { key })), orders);
            }
        }
        if icon_button(ui, set, pos2(foot.right() - 58.0, middle), icon::CAMERA, 15.0, words.say(SHOOT), true) {
            self.does(Deed::Shot, orders);
        }
        if icon_button(ui, set, pos2(foot.right() - 24.0, middle), icon::POWER, 15.0, words.say(OFF), true) {
            self.does(Deed::Close(one.device_id.clone(), true), orders);
        }
    }
}
