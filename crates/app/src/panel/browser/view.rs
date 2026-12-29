//! The page of a tab under its address, or the address of the one that is new.

use super::{
    Browser, DO, Deed, address,
    hands::{Done, page},
    over,
    strip::STRIP,
};
use crate::{
    app::{Order, View},
    panel::{
        Wish,
        cover::{COVERED, cover},
        page::{field, field_id, pill},
    },
    pictures,
    sheet::{Look, icon_button, press, spinner},
    texts::{BACK, FORWARD, OPEN, RELOAD, Text},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::browser::{Direction, Gesture, Sizing};
use egui::{
    Align, Align2, Color32, CornerRadius, Id, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureOptions, Ui,
    UiBuilder, Vec2,
    epaint::RectShape,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const ADDRESS: Text = Text("Address of the page", "Adresse de la page");
const ENTER_ADDRESS: Text = Text("Enter an address", "Saisir une adresse");
const BAD_ADDRESS: Text = Text("Enter a web address (http or https).", "Saisissez une adresse web (http ou https).");
const NEW_HINT: Text = Text(
    "Open a page in this conversation's browser on {}. The agent sees it and can use it.",
    "Ouvrez une page dans le navigateur de cette conversation sur {}. L'agent la voit et peut s'en servir.",
);
const LOADING: Text = Text("Page loading", "Chargement de la page");
const HTTP_ERROR: Text = Text("Page returned HTTP {}", "La page a renvoyé HTTP {}");
const SCRIPTS_FAILED: Text = Text("Failed scripts: {}", "Scripts en échec\u{a0}: {}");
const COVER: Text = Text("This agent controls a browser on {}", "Cet agent contrôle un navigateur sur {}");
const COPY_CUT: Text = Text(
    "The selection was too long: its start was copied.",
    "La sélection était trop longue\u{a0}: son début a été copié.",
);

const BAR: f32 = 46.0;
const NOTE: f32 = 28.0;
/// How long what went wrong shows over a page, in seconds.
const LASTS: f64 = 3.0;

impl Browser {
    pub(super) fn browse(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let whole = ui.max_rect();
        if let Some((text, cut)) = self.copied.take() {
            orders.push(Order::Copy(text));
            self.failed = cut.then(|| (view.set.words.say(COPY_CUT).into(), false));
        }
        self.strip(ui, view, whole.with_max_y(whole.top() + STRIP), orders);
        let under = whole.with_min_y(whole.top() + STRIP);
        let Some(tab) = self.watched().filter(|_| !self.drafts()).cloned() else {
            self.start(ui, view, under, orders);
            self.filmed(ui, view, under, orders);
            return;
        };
        let health = tab.health.unwrap_or_default();
        let words = view.set.words;
        if self.seen != Some(true) {
            let title = words.fill(COVER, &view.store.machine);
            let said = (icon::GLOBE, [&*title, address::host(&tab.url), words.say(COVERED)]);
            let shows = Order::Panel(Wish::Flip(DO.into()));
            let before = orders.len();
            cover(ui, view.set, ("browser cover", under), said, shows, orders);
            if orders.len() > before {
                self.deeds.push(Deed::Watch(true));
            }
            self.filmed(ui, view, under, orders);
            return;
        }
        let bar = under.with_max_y(under.top() + BAR);
        self.bar(ui, view, (bar, health.loading, under.with_min_y(bar.bottom())), orders);
        let mut top = bar.bottom();
        let error = health.http_error.map(|code| words.fill(HTTP_ERROR, code.to_string()));
        let scripts =
            (health.failed_scripts > 0).then(|| words.fill(SCRIPTS_FAILED, health.failed_scripts.to_string()));
        let said = error.into_iter().chain(scripts).collect::<Vec<_>>().join(" · ");
        if !said.is_empty() {
            over::line(ui, view.set, under.with_min_y(top).with_max_y(top + NOTE), &said);
            top += NOTE;
        }
        let room = whole.with_min_y(top);
        if self.report.is_some() {
            return self.reports(ui, view, room, orders);
        }
        let page = ui.scope_builder(UiBuilder::new().max_rect(room), |ui| self.page(ui, view, room, orders)).inner;
        if let Some(page) = page {
            self.list(ui, view, room, page, orders);
        }
        if let Some(asked) = &tab.passkey
            && over::passkey(ui, view.set, room, asked)
        {
            self.does(Deed::Refuse(asked.id.clone()), orders);
        }
        let left = self.filmed(ui, view, room, orders);
        self.tells(ui, view, left);
    }

    /// Says why the last thing was not done, for a while: it covers the foot of a page that may never change.
    fn tells(&mut self, ui: &Ui, view: &View, room: Rect) {
        let Some((problem, _)) = &self.failed else {
            self.told = None;
            return;
        };
        let now = ui.input(|input| input.time);
        let told = self.told.take().filter(|(said, _)| said == problem);
        let (said, until) = told.unwrap_or_else(|| (problem.clone(), now + LASTS));
        if now >= until {
            self.failed = None;
            return;
        }
        over::toast(ui, view.set, room, problem);
        ui.ctx().request_repaint_after_secs((until - now) as f32);
        self.told = Some((said, until));
    }

    /// Back, forward, again, where the page is, a video of it, how it shows, and what else there is. The page is in `room`.
    fn bar(&mut self, ui: &mut Ui, view: &View, (bar, loads, room): (Rect, bool, Rect), orders: &mut Vec<Order>) {
        let (set, words, middle) = (view.set, view.set.words, bar.center().y);
        let ways = [
            (icon::ARROW_LEFT, words.say(BACK), Gesture::History { direction: Direction::Back }),
            (icon::ARROW_RIGHT, words.say(FORWARD), Gesture::History { direction: Direction::Forward }),
            (icon::REFRESH, words.say(RELOAD), Gesture::Reload),
        ];
        for (nth, (mark, name, gesture)) in ways.into_iter().enumerate() {
            let at = pos2(bar.left() + 24.0 + nth as f32 * 32.0, middle);
            if loads && mark == icon::REFRESH {
                spinner(ui, at, 6.0, set.theme.accent_text);
                let held =
                    ui.interact(Rect::from_center_size(at, Vec2::splat(30.0)), Id::unique("loads"), Sense::hover());
                held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.say(LOADING)));
                held.on_hover_text(words.say(LOADING));
            } else if icon_button(ui, set, at, mark, 15.0, name, self.frame.is_some() && !self.paused) {
                self.does(Deed::Did(gesture), orders);
            }
        }
        let ends = [88.0, 56.0, 24.0].map(|end| pos2(bar.right() - end, middle));
        let place = Rect::from_min_max(pos2(bar.left() + 108.0, middle - 16.0), ends[0] + vec2(-20.0, 16.0));
        let entered = field(ui, set, place, (icon::GLOBE, words.say(ADDRESS)), &mut self.address);
        let left = self.edits.follow(ui, field_id(words.say(ADDRESS)), &self.address);
        if entered {
            match address::read(&self.address, address::search(view.store)) {
                Some(url) => {
                    self.address.clone_from(&url);
                    self.does(Deed::Did(Gesture::Navigate { url }), orders);
                }
                None => self.failed = Some((words.say(BAD_ADDRESS).into(), false)),
            }
        } else if left {
            // Who leaves it gave up what they wrote.
            self.address = self.frame.as_ref().map(|page| page.url.clone()).unwrap_or_default();
        }
        self.films(ui, view, ends[0], orders);
        self.display(ui, view, (ends[1], room), orders);
        self.more(ui, view, ends[2], orders);
    }

    /// The new tab: its address, and what became of it.
    fn start(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let round = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
        ui.painter().rect_filled(room, round, theme.card);
        let wide = (room.width() - 48.0).min(440.0);
        let said = words.fill(NEW_HINT, &view.store.machine);
        let mut hint = LayoutJob::single_section(said.clone(), Theme::text(Face::Text, TEXT_META, theme.muted));
        hint.wrap = TextWrapping::wrap_at_width(wide.min(360.0));
        hint.halign = Align::Center;
        let hint = set.job(hint);
        let tall = 40.0 + hint.size().y + 12.0 + 36.0;
        let (middle, mut top) = (room.center().x, (room.center().y - tall / 2.0).max(room.top() + 12.0));
        let mark = set.icon(icon::GLOBE, 22.0, theme.muted);
        ui.painter().galley(pos2(middle - mark.size().x / 2.0, top), mark, theme.muted);
        top += 40.0;
        let size = hint.size();
        let at = Rect::from_min_size(pos2(middle - size.x / 2.0, top), size);
        let held = ui.interact(at, Id::unique("new page"), Sense::hover());
        held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
        ui.painter().galley(pos2(middle, top), hint, theme.muted);
        top += size.y + 12.0;
        let ready = !self.draft.address.trim().is_empty() && !self.draft.opens;
        let (look, ink) = if ready { (Look::Primary, theme.accent_ink) } else { (Look::Outline, theme.muted) };
        let open = set.line(words.say(OPEN), Theme::text(Face::Text, TEXT_META, ink), 120.0);
        let button = open.size().x + 22.0;
        let place = Rect::from_min_size(pos2(middle - wide / 2.0, top), vec2(wide, 36.0));
        if self.draft.new {
            // The click that brought it takes the keyboard away from all else once more, when it was over within a frame.
            let id = field_id(words.say(ENTER_ADDRESS));
            self.draft.new = !ui.memory(|memory| memory.has_focus(id));
            ui.memory_mut(|memory| memory.request_focus(id));
            ui.ctx().request_repaint();
        }
        let before = self.draft.address.clone();
        let entered = pill(ui, set, (place, button + 12.0), words.say(ENTER_ADDRESS), &mut self.draft.address);
        if before != self.draft.address {
            self.failed = None;
        }
        let ground = Rect::from_min_size(pos2(place.right() - button - 5.0, top + 5.0), vec2(button, 26.0));
        let pressed = ui.add_enabled_ui(ready, |ui| {
            let pressed = press(ui, Id::unique("open page"), ground, words.say(OPEN), look, theme);
            ui.painter().galley(ground.center() - open.size() / 2.0, open, ink);
            pressed.clicked()
        });
        if ready && (entered || pressed.inner) {
            match address::read(&self.draft.address, address::search(view.store)) {
                Some(url) => {
                    // Who opens a page wants to see it.
                    self.seen = Some(true);
                    self.does(Deed::Open(url), orders);
                }
                None => self.failed = Some((words.say(BAD_ADDRESS).into(), false)),
            }
        }
        top += 50.0;
        if self.draft.opens {
            let said = set.line(words.say(LOADING), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
            let left = middle - said.size().x / 2.0;
            spinner(ui, pos2(left - 14.0, top + said.size().y / 2.0), 5.0, theme.accent_text);
            ui.painter().galley(pos2(left, top), said, theme.muted);
        } else if let Some((problem, _)) = &self.failed {
            let said = set.text(&**problem, Theme::text(Face::Text, TEXT_META, theme.danger), wide);
            let at = Rect::from_min_size(pos2(middle - said.size().x / 2.0, top), said.size());
            let held = ui.interact(at, Id::unique("not opened"), Sense::hover());
            held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, problem));
            ui.painter().galley(at.min, said, theme.danger);
        }
    }

    /// The picture of the page, as large as the panel or larger. Says where it is.
    fn page(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) -> Option<Rect> {
        if let Some(image) = self.came.take() {
            match &mut self.shown {
                Some(shown) => pictures::over(shown, image),
                None => self.shown = Some(ui.ctx().load_texture("browser", image, TextureOptions::LINEAR)),
            }
        }
        let Some(frame) = self.frame.as_ref().filter(|_| self.shown.is_some()) else {
            spinner(ui, room.center(), 5.0, view.set.theme.accent_text);
            return None;
        };
        let size = vec2(frame.width as f32, frame.height as f32);
        let Some(zoom) = self.zoom else {
            let size = size * (room.size() / size).min_elem();
            let place = Rect::from_min_size(pos2(room.center().x - size.x / 2.0, room.top()), size);
            self.picture(ui, view, (place, room), orders);
            self.fit(ui, room, orders);
            return Some(place);
        };
        let size = size * zoom;
        let mut area = ScrollArea::both().auto_shrink(false);
        if std::mem::take(&mut self.middle.1) {
            area = area.scroll_offset((self.middle.0 * size - room.size() / 2.0).max(Vec2::ZERO));
        }
        let shown = area.show(ui, |ui| {
            let place = ui.allocate_space(size.max(room.size())).1;
            let place = Align2::CENTER_TOP.align_size_within_rect(size, place);
            self.picture(ui, view, (place, room), orders);
            place
        });
        self.middle.0 = (shown.state.clamped_offset() + room.size() / 2.0) / size.max(room.size());
        Some(shown.inner)
    }

    /// What of it is in the room is drawn, with the corners of the panel where it reaches them.
    fn picture(&mut self, ui: &Ui, view: &View, (place, room): (Rect, Rect), orders: &mut Vec<Order>) {
        let (Some(shown), Some(frame)) = (&self.shown, &self.frame) else { return };
        let seen = place.intersect(room);
        let part = |at: Pos2| ((at - place.min) / place.size()).to_pos2();
        let uv = Rect::from_min_max(part(seen.min), part(seen.max));
        let round = if seen.bottom() > room.bottom() - 1.0 { RADIUS_LG } else { 0 };
        let light = if self.paused { Color32::from_gray(110) } else { Color32::WHITE };
        let round = CornerRadius { sw: round, se: round, ..CornerRadius::ZERO };
        ui.painter().add(RectShape::filled(seen, round, light).with_texture(shown.id(), uv));
        let held = ui.interact(place, page(), Sense::click_and_drag());
        held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &frame.title));
        if held.has_focus() {
            ui.painter().rect_stroke(seen, round, Stroke::new(1.0, view.set.theme.accent), StrokeKind::Inside);
        }
        if self.paused {
            return over::paused(ui, view.set, seen);
        }
        // While one of its lists is open, all goes to that.
        if self.choice.is_some() {
            return self.chooses(ui, &held, orders);
        }
        let size = (frame.width, frame.height);
        for done in self.hand.does(ui, &held, place, size, self.zoom.is_none()) {
            let deed = match done {
                Done::Did(gesture) => Deed::Did(gesture),
                Done::Copy { cut } => Deed::Copy { cut },
            };
            self.does(deed, orders);
        }
    }

    /// The page is made as large as the panel, once that is still.
    fn fit(&mut self, ui: &Ui, room: Rect, orders: &mut Vec<Order>) {
        let (width, height) = (room.width() as u32, room.height() as u32);
        // One that has a size of its own keeps it.
        if self.paused || self.frame.as_ref().is_some_and(|frame| frame.sizing == Sizing::Pinned) {
            return;
        }
        if self.fits != Some((width, height)) && !ui.input(|input| input.pointer.any_down()) {
            self.fits = Some((width, height));
            let fits = Gesture::Viewport { width, height, fit: Some(true), follow: Some(true) };
            self.does(Deed::Did(fits), orders);
        }
    }
}
