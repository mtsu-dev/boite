//! A line that is one of a few things: side by side while they are few, in a menu otherwise.

use super::{CONTROL, Form};
use crate::{
    menu,
    sheet::{Look, press},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use egui::{Color32, Galley, Rect, Role, Sense, StrokeKind, WidgetInfo, pos2, vec2};
use std::sync::Arc;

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
        let sizes: Vec<_> = all.iter().map(|(_, text)| self.choice(text, muted).size().x + 28.0).collect();
        if track_wide(&sizes) > room {
            self.menu(name, about, all, at)
        } else {
            self.beside(name, about, all, at, &sizes)
        }
    }

    fn choice(&self, text: &str, ink: Color32) -> Arc<Galley> {
        self.view.set.line(text, Theme::text(Face::Text, TEXT_META, ink), 280.0)
    }

    fn menu<T: Copy + PartialEq>(&mut self, name: &str, about: &str, all: &[(T, String)], at: T) -> Option<T> {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let now = all.iter().find(|(one, _)| *one == at).map_or("", |(_, text)| text);
        let text = self.choice(now, theme.foreground);
        let wide = text.size().x + 44.0;
        let rect = self.line(name, about, wide);
        let button = Rect::from_center_size(rect.center(), vec2(wide, CONTROL));
        let id = self.ui.scope_id().with(("pick", name));
        let pressed = press(self.ui, id, button, &format!("{name}: {now}"), Look::Outline, theme);
        self.ui.painter().galley(button.left_center() + vec2(14.0, -text.size().y / 2.0), text, theme.foreground);
        let chevron = set.icon(icon::CHEVRON_DOWN, 12.0, theme.suggestion);
        self.ui.painter().galley(button.right_center() + vec2(-24.0, -6.0 - 3.0), chevron, theme.suggestion);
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

    fn beside<T: Copy + PartialEq>(
        &mut self,
        name: &str,
        about: &str,
        all: &[(T, String)],
        at: T,
        sizes: &[f32],
    ) -> Option<T> {
        let wide = track_wide(sizes);
        let rect = self.line(name, about, wide);
        let track = Rect::from_center_size(rect.center(), vec2(wide, CONTROL));
        self.segments(track, (name, Role::RadioButton), all, at, sizes)
    }

    /// The parts of a page, over its cards: one of them shows at a time.
    pub fn tabs<T: Copy + PartialEq>(&mut self, name: &str, all: &[(T, String)], at: T) -> Option<T> {
        let muted = self.view.set.theme.muted;
        let sizes: Vec<_> = all.iter().map(|(_, text)| self.choice(text, muted).size().x + 28.0).collect();
        let track = self.ui.allocate_exact_size(vec2(track_wide(&sizes), CONTROL), Sense::hover()).0;
        let list = self.ui.interact(track, self.ui.scope_id().with(("tabs", name)), Sense::hover());
        list.widget_info(|| WidgetInfo::labeled(Role::TabList, true, name));
        self.ui.add_space(16.0);
        self.segments(track, (name, Role::Tab), all, at, &sizes)
    }

    fn segments<T: Copy + PartialEq>(
        &self,
        track: Rect,
        (name, role): (&str, Role),
        all: &[(T, String)],
        at: T,
        sizes: &[f32],
    ) -> Option<T> {
        let theme = self.view.set.theme;
        self.ui.painter().rect(track, RADIUS_MD, theme.frame, Theme::hairline(theme.border), StrokeKind::Inside);
        let (mut left, mut chosen) = (track.left() + 3.0, None);
        for ((one, text), size) in all.iter().zip(sizes) {
            let on = *one == at;
            let place = Rect::from_min_size(pos2(left, track.top() + 3.0), vec2(*size, CONTROL - 6.0));
            if on {
                let edge = Theme::hairline(theme.edge);
                self.ui.painter().rect(place, RADIUS_SM, theme.surface_3, edge, StrokeKind::Inside);
            }
            let id = self.ui.scope_id().with(("pick", name, text));
            let pressed = press(self.ui, id, place, text, if on { Look::Drawn } else { Look::Bare }, theme);
            pressed.widget_info(|| WidgetInfo::selected(role, true, on, text));
            let text = self.choice(text, if on { theme.foreground } else { theme.muted });
            self.ui.painter().galley(place.center() - text.size() / 2.0, text, theme.muted);
            chosen = chosen.or((pressed.clicked() && !on).then_some(*one));
            left += size + 2.0;
        }
        chosen
    }
}

fn track_wide(sizes: &[f32]) -> f32 {
    sizes.iter().sum::<f32>() + 2.0 * sizes.len() as f32 + 4.0
}
