//! The screen of a program under whose hand it is in, over what goes there without a keyboard.

use super::{
    Deed, Screens,
    hand::{screen, written},
};
use crate::{
    app::{Order, View, late},
    over,
    panel::page::pill,
    phone, pictures,
    sheet::{Look, press},
    texts::{SEND, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::screens::{Act, Screen};
use egui::{
    Align, Align2, Color32, Id, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, TextureOptions, Ui, Vec2,
    WidgetInfo, emath::GuiRounding, pos2, text::LayoutJob, vec2,
};

const EMPTY: Text = Text(
    "Nothing on the screen yet. As soon as the agent starts a game or a program, it shows here.",
    "Rien à l'écran pour l'instant. Dès que l'agent lance un jeu ou un programme, il s'affiche ici.",
);
const ENDED: Text =
    Text("{} is over. The next one shows here by itself.", "{} est terminé. Le suivant s'affichera ici tout seul.");
const STARTING: Text = Text("The picture is on its way", "L'image arrive");
const FAILED: Text = Text(
    "The screen does not show: {}. Boite tries again by itself.",
    "L'écran ne s'affiche pas\u{a0}: {}. Boite réessaie tout seul.",
);
const PICTURE: Text = Text("Live screen of {}", "Écran en direct de {}");
const WATCHING: Text = Text("You are watching", "Vous regardez");
const YOURS: Text = Text("You have control", "Vous avez la main");
const THEIRS: Text = Text("Controlled from another device", "Piloté depuis un autre appareil");
const TAKE: Text = Text("Take control", "Prendre la main");
const GIVE: Text = Text("Give back", "Rendre la main");
const DESK: Text = Text(
    "Every key goes to the screen. Press Escape twice to give control back.",
    "Toutes les touches vont à l'écran. Appuyez deux fois sur Échap pour rendre la main.",
);
const AWAY: Text = Text("Click the screen to type in it again.", "Cliquez sur l'écran pour y écrire de nouveau.");
const TOUCH: Text =
    Text("Touch the screen to click, slide to drag.", "Touchez l'écran pour cliquer, glissez pour déplacer.");
const WRITE: Text = Text("Type into the focused field", "Écrire dans le champ actif");
/// What a phone has no keys for, by the sign or the word on it.
const KEYS: [(&str, Text, Option<char>); 8] = [
    ("Escape", Text("Escape", "Échap"), None),
    ("space", Text("Space", "Espace"), None),
    ("Return", Text("Enter", "Entrée"), None),
    ("BackSpace", Text("Delete", "Effacer"), None),
    ("Left", Text("Left", "Gauche"), Some(icon::ARROW_LEFT)),
    ("Up", Text("Up", "Haut"), Some(icon::ARROW_UP)),
    ("Down", Text("Down", "Bas"), Some(icon::ARROW_DOWN)),
    ("Right", Text("Right", "Droite"), Some(icon::ARROW_RIGHT)),
];

const STRIP: f32 = 38.0;
const BAR: f32 = 46.0;
const EDGE: f32 = 8.0;
const BUTTON: f32 = 30.0;
/// What a finger needs.
const TALL: f32 = 44.0;

/// Whether fingers do it, which have keys drawn for them.
fn is_touched(ui: &Ui) -> bool {
    phone::is_on(ui.ctx()) || over::is_touched()
}

impl Screens {
    pub(super) fn draw(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        if !view.store.connected && !self.stale {
            self.cut();
        }
        let (set, words, mut room) = (view.set, view.set.words, ui.max_rect());
        if self.all().len() > 1 {
            self.strip(ui, view, room.with_max_y(room.top() + STRIP), orders);
            room.min.y += STRIP;
        }
        let watched = self.watched().cloned();
        if let Some(one) = &watched {
            self.bar(ui, view, room.with_max_y(room.top() + BAR), one, orders);
            room.min.y += BAR;
        }
        room.max.y -= self.foot(ui, view, room, orders);
        self.picture(ui, view, watched.as_ref(), room, orders);
        if self.watched().is_some() && self.asked.is_none() {
            self.does(Deed::Next, orders);
        }
        if self.is_live() {
            return;
        }
        let said = match (&self.there, &watched, &self.failed, &self.last) {
            (None, ..) => return,
            (Some(Err(problem)), ..) => problem.clone(),
            (_, Some(_), Some(why), _) => words.fill(FAILED, words.kept(why).trim_end_matches('.')),
            (_, Some(_), None, _) => words.say(STARTING).into(),
            (_, None, _, Some(last)) => words.fill(ENDED, &last.title),
            (_, None, _, None) => words.say(EMPTY).into(),
        };
        let mut job = LayoutJob::single_section(said.clone(), Theme::text(Face::Text, TEXT_META, set.theme.foreground));
        (job.wrap.max_width, job.halign) = (room.width().min(388.0) - 48.0, Align::Center);
        let text = set.job(job);
        let place = Align2::CENTER_CENTER.align_size_within_rect(text.size(), room);
        if watched.is_none() && self.last.is_none() {
            let mark = set.icon(icon::MONITOR, 22.0, set.theme.muted);
            let at = place.center_top() - vec2(mark.size().x / 2.0, 12.0 + mark.size().y);
            ui.painter().galley(at, mark, set.theme.muted);
        }
        let held = ui.interact(place, Id::unique("screen says"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        ui.painter().galley(place.center_top(), text, set.theme.foreground);
    }

    /// The programs that run at once.
    fn strip(&mut self, ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (set, theme) = (view.set, view.set.theme);
        let on = self.watched().map(|one| one.id.clone());
        let all: Vec<_> = self.all().iter().map(|one| (one.id.clone(), one.title.clone())).collect();
        let wide = ((place.width() - 16.0) / all.len() as f32).clamp(40.0, 180.0);
        for (nth, (id, title)) in all.into_iter().enumerate() {
            let at = pos2(place.left() + 8.0 + nth as f32 * wide, place.top() + 4.0);
            let ground = Rect::from_min_size(at, vec2(wide - 2.0, BUTTON));
            let is_on = on.as_ref() == Some(&id);
            let pressed = press(ui, Id::unique(("screen", id.as_str())), ground, &title, Look::Bare, theme);
            pressed.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_on, &title));
            if is_on {
                ui.painter().rect_filled(ground, RADIUS_MD, theme.active);
            }
            let ink = if is_on { theme.foreground } else { theme.muted };
            let label = set.line(&*title, Theme::text(Face::Text, TEXT_META, ink), (wide - 22.0).max(0.0));
            ui.painter().galley(ground.left_center() + vec2(10.0, -label.size().y / 2.0), label, ink);
            if pressed.on_hover_text(&title).clicked() && !is_on {
                self.does(Deed::Look(id), orders);
            }
        }
    }

    /// Whose hand it is in, and the button that changes it.
    fn bar(&mut self, ui: &mut Ui, view: &View, place: Rect, one: &Screen, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let has = self.turn.is_some();
        let (said, ink, dot) = match () {
            () if has => (YOURS, theme.foreground, theme.accent),
            () if self.is_elsewhere(one) => (THEIRS, theme.muted, theme.success),
            () => (WATCHING, theme.muted, theme.success),
        };
        let (name, look, deed) =
            if has { (GIVE, Look::Outline, Deed::Give) } else { (TAKE, Look::Primary, Deed::Take) };
        let ready = has || self.is_live() && !self.takes;
        let (name, look) = (words.say(name), if ready { look } else { Look::Outline });
        let on = match look {
            Look::Primary => theme.accent_ink,
            _ if ready => theme.foreground,
            _ => theme.faint,
        };
        let label = set.line(name, Theme::text(Face::Medium, TEXT_META, on), 200.0);
        let tall = if phone::is_on(ui.ctx()) { 36.0 } else { BUTTON };
        let size = vec2(label.size().x + 24.0, tall);
        let ground = Rect::from_min_size(pos2(place.right() - 12.0 - size.x, place.center().y - tall / 2.0), size);
        let clicked = ui.add_enabled_ui(ready, |ui| {
            let pressed = press(ui, Id::unique("screen control"), ground, name, look, theme);
            ui.painter().galley(ground.center() - label.size() / 2.0, label, on);
            pressed.clicked()
        });
        ui.painter().circle_filled(place.left_center() + vec2(18.0, 0.0), 4.0, dot);
        let face = if has { Face::Medium } else { Face::Text };
        let state = set.line(words.say(said), Theme::text(face, TEXT_META, ink), ground.left() - place.left() - 42.0);
        let at = Rect::from_min_size(place.left_center() + vec2(30.0, -state.size().y / 2.0), state.size());
        let held = ui.interact(at, Id::unique("screen state"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Status, true, words.say(said)));
        ui.painter().galley(at.min, state, ink);
        if clicked.inner {
            if has {
                late::expected(ui.ctx());
            }
            self.does(deed, orders);
        }
    }

    fn picture(&mut self, ui: &Ui, view: &View, one: Option<&Screen>, room: Rect, orders: &mut Vec<Order>) {
        if let Some(image) = self.came.take() {
            match &mut self.shown {
                Some(shown) => pictures::over(shown, image),
                None => self.shown = Some(ui.ctx().load_texture("agent screen", image, TextureOptions::LINEAR)),
            }
        }
        let (Some(shown), Some(last)) = (&self.shown, &self.last) else { return };
        let (room, size) = (room.shrink(EDGE), last.size);
        let fits = size * (room.size() / size).min_elem().max(0.0);
        // Pixel for pixel, or its letters blur.
        let place = Align2::CENTER_CENTER.align_size_within_rect(fits, room);
        let place = place.round_to_pixels(ui.ctx().pixels_per_point());
        let light = if self.is_live() { Color32::WHITE } else { Color32::from_white_alpha(77) };
        ui.painter().image(shown.id(), place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), light);
        let has = self.turn.is_some() && one.is_some_and(|one| one.id == last.of);
        let held = ui.interact(place, screen(), if has { Sense::click_and_drag() } else { Sense::hover() });
        let name = view.set.words.fill(PICTURE, &last.title);
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, &name));
        if !has || !place.is_positive() {
            return;
        }
        if std::mem::take(&mut self.lands) {
            held.request_focus();
            late::expected(ui.ctx());
        }
        // The line is whole while the keys go there too. A phone has its own, which always do.
        let (line, around) = (Stroke::new(2.0, view.set.theme.accent), place.expand(1.0));
        if held.has_focus() || is_touched(ui) {
            ui.painter().rect_stroke(place, 0, line, StrokeKind::Outside);
        } else {
            let corners = [around.left_top(), around.right_top(), around.right_bottom(), around.left_bottom()];
            let way: Vec<_> = corners.into_iter().chain([around.left_top()]).collect();
            ui.painter().extend(Shape::dashed_line(&way, line, 6.0, 5.0));
        }
        if held.clicked_elsewhere() {
            held.surrender_focus();
        }
        let (did, gives_back) = self.hand.does(ui, &held, place, size);
        if !did.is_empty() {
            self.does(Deed::Did(did), orders);
        }
        if gives_back {
            late::expected(ui.ctx());
            held.surrender_focus();
            self.does(Deed::Give, orders);
        }
    }

    /// What helps whoever has control, and why the last thing was not done. Says how tall it is.
    fn foot(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) -> f32 {
        let (set, words, has) = (view.set, view.set.words, self.turn.is_some());
        let touched = is_touched(ui);
        let hint = match () {
            () if touched => TOUCH,
            () if super::is_on_screen(ui.ctx()) => DESK,
            () => AWAY,
        };
        let (said, ink) = match &self.problem {
            Some(problem) => (problem.clone(), set.theme.danger),
            None if has => (words.say(hint).to_owned(), set.theme.muted),
            None => return 0.0,
        };
        let write = |said: &str| set.text(said, Theme::text(Face::Text, TEXT_META, ink), room.width() - 28.0);
        let text = write(&said);
        let keys = if has && touched { 2.0 * (TALL + 8.0) } else { 0.0 };
        // The picture stays where it is, whoever has the keys: the click that takes them back lands where it aims.
        let hints: &[Text] = if has && !touched { &[DESK, AWAY] } else { &[] };
        let most = hints.iter().map(|hint| write(words.say(*hint)).size().y).fold(text.size().y, f32::max);
        let tall = most + 20.0 + keys;
        let foot = room.with_min_y(room.bottom() - tall);
        let at = Rect::from_min_size(foot.left_top() + vec2(14.0, keys + 10.0), text.size());
        let held = ui.interact(at, Id::unique("screen told"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        ui.painter().galley(at.min, text, ink);
        if keys > 0.0 {
            self.keys(ui, view, foot.with_max_y(foot.top() + keys), orders);
        }
        tall
    }

    /// The keys that a phone lacks, each down for as long as the finger is: a game holds its keys.
    fn keys(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let mut done = Vec::new();
        // A word takes more than a sign.
        let share = |mark: &Option<char>| if mark.is_some() { 1.0 } else { 1.35 };
        let shares = KEYS.iter().map(|(.., mark)| share(mark)).sum::<f32>();
        let part = ((place.width() - 24.0 + 6.0) / shares).min(56.0);
        let mut left = place.left() + 12.0;
        for (key, name, mark) in KEYS {
            let (wide, name) = (part * share(&mark), words.say(name));
            let ground = Rect::from_min_size(pos2(left, place.top() + 4.0), vec2(wide - 6.0, TALL));
            left += wide;
            let pressed = press(ui, Id::unique(("screen key", key)), ground, name, Look::Outline, theme);
            let sign = match mark {
                Some(mark) => set.icon(mark, 16.0, theme.foreground),
                None => set.line(name, Theme::text(Face::Text, 12.0, theme.foreground), wide - 8.0),
            };
            ui.painter().galley(ground.center() - sign.size() / 2.0, sign, theme.foreground);
            self.hand.thumb(&pressed, key, &mut done);
        }
        let line =
            Rect::from_min_size(pos2(place.left() + 12.0, place.top() + TALL + 10.0), vec2(place.width() - 24.0, TALL));
        let sends = Rect::from_center_size(line.right_center() - vec2(24.0, 0.0), Vec2::splat(36.0));
        let entered = pill(ui, set, (line, 48.0), words.say(WRITE), &mut self.text);
        let pressed = press(ui, Id::unique("screen sends"), sends, words.say(SEND), Look::Bare, theme);
        let mark = set.icon(icon::ARROW_UP, 16.0, theme.muted);
        ui.painter().galley(sends.center() - mark.size() / 2.0, mark, theme.muted);
        if entered || pressed.clicked() {
            done.extend(written(&std::mem::take(&mut self.text)));
            if entered {
                done.extend([true, false].map(|down| Act::Key { key: "Return".into(), down }));
            }
        }
        if !done.is_empty() {
            self.does(Deed::Did(done), orders);
        }
    }
}
