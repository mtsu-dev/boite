//! A line that is one of a few things: side by side while they are few, in a menu otherwise.

use super::{CONTROL, Form, TEXT_HEAD};
use crate::{
    menu,
    sheet::{Look, ink, press},
    texts::CHOOSE,
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Color32, Galley, Rect, Response, Role, Sense, StrokeKind, WidgetInfo, pos2, vec2};
use std::sync::Arc;

/// What a button that opens a menu has around its name: its sides, and the chevron apart from it.
const AFTER: f32 = 52.0;
/// Between the sign before a name and the name.
const SIGN: f32 = 6.0;
/// How tall the track of a few choices is, and what is around the name of each: on a page, then in a small card.
const TRACK: [f32; 2] = [38.0, 32.0];
const AROUND: [f32; 2] = [30.0, 22.0];
/// The same on a phone, where they share the width of the card.
const PHONE_AROUND: f32 = 14.0;
/// Between a name and the choices at the end of its line, on a page, then in a small card.
const APART: [f32; 2] = [24.0, 10.0];

impl Form<'_> {
    pub fn pick<T: Copy + PartialEq>(&mut self, name: &str, about: &str, all: &[(T, String)], at: T) -> Option<T> {
        self.within(name, about, all, at, if all.len() > 4 { 0.0 } else { 460.0 })
    }

    /// The same for a few more that a person has to see at once.
    pub fn ways<T: Copy + PartialEq>(&mut self, name: &str, all: &[(T, String)], at: T) -> Option<T> {
        self.within(name, "", all, at, self.ui.available_width() - 160.0)
    }

    fn within<T: Copy + PartialEq>(
        &mut self,
        name: &str,
        about: &str,
        all: &[(T, String)],
        at: T,
        room: f32,
    ) -> Option<T> {
        let muted = self.view.set.theme.muted;
        let sign = self.signs.map_or(0.0, |(_, wide)| wide + SIGN);
        // On a phone they share the width of the card: it is enough that they fit there.
        let around = if self.is_phone() { PHONE_AROUND } else { self.around() };
        let sizes: Vec<_> = all.iter().map(|(_, text)| self.choice(text, muted).size().x + around + sign).collect();
        if track_wide(&sizes) > room.min(self.wide()) {
            self.signs = None;
            self.menu(name, about, all, at)
        } else {
            self.beside(name, about, all, at, &sizes)
        }
    }

    fn choice(&self, text: &str, ink: Color32) -> Arc<Galley> {
        self.view.set.line(text, Theme::text(Face::Text, TEXT_META, ink), 280.0)
    }

    /// In a menu however few they are: what a machine has, by names of any length.
    pub fn menu<T: Copy + PartialEq>(&mut self, name: &str, about: &str, all: &[(T, String)], at: T) -> Option<T> {
        let (now, wide) = self.chosen(all, at);
        let rect = self.line(name, about, wide);
        let button = Rect::from_center_size(rect.center(), vec2(wide, CONTROL));
        self.offer(button, (name, now, Look::Outline), all, at)
    }

    /// The same on its own, beside others of a row.
    pub fn among<T: Copy + PartialEq>(&mut self, name: &str, all: &[(T, String)], at: T) -> Option<T> {
        let (now, wide) = self.chosen(all, at);
        let button = self.ui.allocate_exact_size(vec2(wide, CONTROL), Sense::hover()).0;
        self.ui.add_space(8.0);
        self.offer(button, (name, now, Look::Outline), all, at)
    }

    /// The same at the end of a line, as tall as a field beside it. What comes next ends before it.
    pub fn end_menu<T: Copy + PartialEq>(
        &mut self,
        right: &mut f32,
        middle: f32,
        name: &str,
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let (now, wide) = self.chosen(all, at);
        let button = Rect::from_min_size(pos2(*right - wide, middle - CONTROL / 2.0), vec2(wide, CONTROL));
        *right = button.left() - 12.0;
        self.offer(button, (name, now, Look::Outline), all, at)
    }

    /// The same at the end of a line, as quiet as what is beside it. What comes next ends before it.
    pub fn end_pick<T: Copy + PartialEq>(
        &mut self,
        right: &mut f32,
        middle: f32,
        name: &str,
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let (now, wide) = self.chosen(all, at);
        let button = Rect::from_min_size(pos2(*right - wide, middle - 14.0), vec2(wide, 28.0));
        *right = button.left() - 4.0;
        self.offer(button, (name, now, Look::Bare), all, at)
    }

    /// The same that begins there. What comes next begins after it.
    pub fn start_pick<T: Copy + PartialEq>(
        &mut self,
        left: &mut f32,
        middle: f32,
        name: &str,
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let mut right = *left + self.chosen(all, at).1;
        *left = right + 4.0;
        self.end_pick(&mut right, middle, name, all, at)
    }

    /// A small round choice of a row, which is on or off by itself.
    pub fn pill(&mut self, name: &str, on: bool) -> Response {
        let theme = self.view.set.theme;
        let text = self.choice(name, theme.foreground);
        let place = self.ui.allocate_exact_size(vec2(text.size().x + 20.0, 26.0), Sense::hover()).0;
        self.ui.add_space(6.0);
        let pressed = press(self.ui, self.ui.scope_id().with(("pill", name)), place, name, Look::Drawn, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
        let lit = crate::motion::light(self.ui.ctx(), pressed.id, on || pressed.hovered());
        let ground = theme.card.lerp_to_gamma(theme.surface_3, lit);
        self.ui.painter().rect_filled(place, 13, ground);
        self.ui.painter().galley(place.center() - text.size() / 2.0, text, theme.foreground);
        pressed
    }

    /// What is chosen, and how wide the button that says it is.
    fn chosen<'t, T: Copy + PartialEq>(&self, all: &'t [(T, String)], at: T) -> (&'t str, f32) {
        let now = all.iter().find(|(one, _)| *one == at);
        let now = now.map_or(self.view.set.words.say(CHOOSE), |(_, text)| text);
        (now, self.choice(now, self.view.set.theme.foreground).size().x + AFTER)
    }

    fn offer<T: Copy + PartialEq>(
        &mut self,
        button: Rect,
        (name, now, look): (&str, &str, Look),
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let set = self.view.set;
        let ink = if look == Look::Bare { set.theme.muted } else { set.theme.foreground };
        let pressed = self.opener(button, (name, now), look, self.choice(now, ink));
        let mut chosen = None;
        menu::under(&pressed, |ui| {
            for (one, text) in all {
                if menu::choice(ui, set, *one == at, text, None) {
                    chosen = Some(*one);
                    ui.close();
                }
            }
        });
        chosen.filter(|one| *one != at)
    }

    /// A line that says what is chosen in its own face, and opens what it is chosen from.
    pub fn opens_on(&mut self, name: &str, about: &str, now: &str, face: Face) -> Response {
        let ink = self.view.set.theme.foreground;
        let text = self.view.set.line(now, Theme::text(face, TEXT_META, ink), 280.0);
        let wide = text.size().x + AFTER;
        let rect = self.line(name, about, wide);
        let button = Rect::from_center_size(rect.center(), vec2(wide, CONTROL));
        self.opener(button, (name, now), Look::Outline, text)
    }

    fn opener(&self, button: Rect, (name, now): (&str, &str), look: Look, text: Arc<Galley>) -> Response {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let id = self.ui.scope_id().with(("pick", name));
        let pressed = press(self.ui, id, button, &format!("{name}: {now}"), look, theme);
        self.ui.painter().galley(button.left_center() + vec2(13.0, -text.size().y / 2.0), text, theme.foreground);
        let chevron = set.icon(icon::CHEVRON_DOWN, 14.0, theme.muted);
        let at = button.right_center() + vec2(-27.0, -chevron.size().y / 2.0);
        self.ui.painter().galley(at, chevron, theme.muted);
        pressed
    }

    fn beside<T: Copy + PartialEq>(
        &mut self,
        name: &str,
        about: &str,
        all: &[(T, String)],
        at: T,
        sizes: &[f32],
    ) -> Option<T> {
        let sizes: Vec<_> =
            sizes.iter().map(|size| size + if self.is_phone() { self.around() - PHONE_AROUND } else { 0.0 }).collect();
        let (wide, tall) = (track_wide(&sizes), self.track());
        let (face, size) = if self.small { (Face::Text, TEXT_BODY) } else { (Face::Medium, TEXT_HEAD) };
        let ink = self.view.set.theme.foreground;
        let named = self.view.set.line(name, Theme::text(face, size, ink), f32::INFINITY).size().x;
        let named = named + if self.sign.is_some() { 32.0 } else { 0.0 };
        // Where the name has no room beside them, they are under it.
        let track = if named + APART[self.small as usize] + wide <= self.wide() {
            let rect = self.line(name, about, wide);
            Rect::from_center_size(rect.center(), vec2(wide, tall))
        } else {
            self.line(name, about, 0.0);
            if self.is_phone() {
                let place = self.more(46.0 + 14.0);
                return self.spread_over(place.with_max_y(place.top() + 46.0), (name, Role::RadioButton), all, at);
            }
            Rect::from_min_size(self.more(tall + 14.0).min, vec2(wide, tall))
        };
        self.segments(track, (name, Role::RadioButton), all, at, &sizes)
    }

    /// How tall the track is here, and what is around each name in it.
    const fn track(&self) -> f32 {
        TRACK[self.small as usize]
    }

    const fn around(&self) -> f32 {
        AROUND[self.small as usize]
    }

    /// The parts of a page, over its cards: one of them shows at a time.
    pub fn tabs<T: Copy + PartialEq>(&mut self, name: &str, all: &[(T, String)], at: T) -> Option<T> {
        let sizes = self.tab_sizes(all);
        let track = self.ui.allocate_exact_size(vec2(track_wide(&sizes), self.track()), Sense::hover()).0;
        self.ui.add_space(16.0);
        self.tabs_in(track, name, all, at, &sizes)
    }

    /// The same in a place that they fill, each as wide as the others.
    pub fn tabs_over<T: Copy + PartialEq>(&mut self, track: Rect, name: &str, all: &[(T, String)], at: T) -> Option<T> {
        let each = (track.width() - track_wide(&[])) / all.len() as f32 - 2.0;
        self.tabs_in(track, name, all, at, &vec![each; all.len()])
    }

    fn spread_over<T: Copy + PartialEq>(
        &mut self,
        track: Rect,
        what: (&str, Role),
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let each = (track.width() - track_wide(&[])) / all.len() as f32 - 2.0;
        self.segments(track, what, all, at, &vec![each; all.len()])
    }

    /// The same on a line that other things are on, before this place. What comes next ends before them.
    pub fn tabs_end<T: Copy + PartialEq>(
        &mut self,
        (right, middle): (&mut f32, f32),
        name: &str,
        all: &[(T, String)],
        at: T,
    ) -> Option<T> {
        let sizes = self.tab_sizes(all);
        let track = vec2(track_wide(&sizes), self.track());
        let track = Rect::from_min_size(pos2(*right - track.x, middle - track.y / 2.0), track);
        *right = track.left() - 8.0;
        self.tabs_in(track, name, all, at, &sizes)
    }

    fn tab_sizes<T>(&self, all: &[(T, String)]) -> Vec<f32> {
        let muted = self.view.set.theme.muted;
        all.iter().map(|(_, text)| self.choice(text, muted).size().x + self.around()).collect()
    }

    fn tabs_in<T: Copy + PartialEq>(
        &mut self,
        track: Rect,
        name: &str,
        all: &[(T, String)],
        at: T,
        sizes: &[f32],
    ) -> Option<T> {
        let list = self.ui.interact(track, self.ui.scope_id().with(("tabs", name)), Sense::hover());
        list.widget_info(|| WidgetInfo::labeled(Role::TabList, true, name));
        self.segments(track, (name, Role::Tab), all, at, sizes)
    }

    fn segments<T: Copy + PartialEq>(
        &mut self,
        track: Rect,
        (name, role): (&str, Role),
        all: &[(T, String)],
        at: T,
        sizes: &[f32],
    ) -> Option<T> {
        let theme = self.view.set.theme;
        self.ui.painter().rect(
            track,
            RADIUS_MD,
            theme.frame,
            Theme::hairline(theme.frame.blend(theme.border)),
            StrokeKind::Inside,
        );
        let (signs, mut left, mut chosen) = (self.signs.take(), track.left() + 3.0, None);
        self.pointed = None;
        for (nth, ((one, text), size)) in all.iter().zip(sizes).enumerate() {
            let on = *one == at;
            let place = Rect::from_min_size(pos2(left, track.top() + 3.0), vec2(*size, track.height() - 6.0));
            if on {
                let edge = Theme::hairline(theme.lit().blend(theme.edge));
                self.ui.painter().rect(place, RADIUS_SM, theme.lit(), edge, StrokeKind::Inside);
            }
            let id = self.ui.scope_id().with(("pick", name, text));
            let pressed = press(self.ui, id, place, text, if on { Look::Drawn } else { Look::Bare }, theme);
            pressed.widget_info(|| WidgetInfo::selected(role, true, on, text));
            if pressed.hovered() || pressed.has_focus() {
                self.pointed = Some(nth);
            }
            let ink = if on { theme.foreground } else { ink(self.ui, &pressed, theme) };
            let text = self.choice(text, ink);
            let room = if let Some((sign, wide)) = signs {
                let start = place.center().x - (wide + SIGN + text.size().x) / 2.0;
                sign(self.ui.painter(), pos2(start + wide / 2.0, place.center().y), nth, ink);
                let after = start + wide + SIGN;
                Rect::from_x_y_ranges(after..=after + text.size().x, place.y_range())
            } else {
                place
            };
            self.ui.painter().galley(room.center() - text.size() / 2.0, text, theme.muted);
            chosen = chosen.or((pressed.clicked() && !on).then_some(*one));
            left += size + 2.0;
        }
        chosen
    }
}

fn track_wide(sizes: &[f32]) -> f32 {
    sizes.iter().sum::<f32>() + 2.0 * sizes.len() as f32 + 4.0
}
