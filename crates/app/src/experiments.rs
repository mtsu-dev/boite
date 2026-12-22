//! What may become part of the window one day. Each is off until a person switches it on, and costs nothing until then.

use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, icon_button, press},
    theme::{Face, RADIUS_LG, TEXT_META, TEXT_TITLE, Theme, icon},
};
use egui::{Align2, Context, Frame, Id, Modal, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const WIDE: f32 = 460.0;
const ROW: f32 = 68.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Experiment {
    /// A turn as the wave of what was done in it, and the results it left.
    Wave,
    /// A team as a line of work for each of its agents, on the same clock.
    Score,
}

/// Those that are on.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Value>")]
pub struct Experiments(HashSet<Experiment>);

impl From<Vec<Value>> for Experiments {
    /// As the person left them. One that this build no longer has is not on.
    fn from(kept: Vec<Value>) -> Self {
        Self(kept.into_iter().filter_map(|name| serde_json::from_value(name).ok()).collect())
    }
}

impl Experiments {
    pub fn is_on(&self, one: Experiment) -> bool {
        self.0.contains(&one)
    }

    pub fn flip(&mut self, one: Experiment) {
        if !self.0.remove(&one) {
            self.0.insert(one);
        }
    }

    /// The list of them, each with its switch. Says whether it stays.
    pub fn show(&self, ctx: &Context, set: &Setter, orders: &mut Vec<Order>) -> bool {
        let all = [Experiment::Wave, Experiment::Score];
        let ground = Frame::new().fill(set.theme.surface_2).stroke(Theme::hairline(set.theme.edge));
        let modal = Modal::new(Id::unique("experiments")).frame(ground.corner_radius(RADIUS_LG)).show(ctx, |ui| {
            let size = vec2(WIDE, 70.0 + ROW * all.len() as f32);
            let place = ui.allocate_exact_size(size, Sense::hover()).0;
            let mut sheet = Sheet::default();
            let title =
                set.line(set.words.experiments, Theme::text(Face::Title, TEXT_TITLE, set.theme.foreground), WIDE);
            sheet.text(pos2(20.0, 28.0 - title.size().y / 2.0), title);
            for (nth, one) in all.into_iter().enumerate() {
                let (name, line) = set.words.experiment(one);
                let top = 54.0 + nth as f32 * ROW;
                let name = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.foreground), WIDE);
                sheet.mark(Align2::LEFT_TOP, pos2(20.0, top + 6.0), name);
                let line = set.text(line, Theme::text(Face::Text, TEXT_META, set.theme.muted), WIDE - 110.0);
                sheet.text(pos2(20.0, top + 27.0), line);
            }
            sheet.draw(ui, Id::unique("experiments").with("list"), place.min, orders);
            for (nth, one) in all.into_iter().enumerate() {
                let at = place.min + vec2(WIDE - 38.0, 54.0 + (nth as f32 + 0.5) * ROW);
                if switch(ui, set, at, set.words.experiment(one).0, self.is_on(one)) {
                    orders.push(Order::Try(one));
                }
            }
            icon_button(ui, set, place.right_top() + vec2(-28.0, 28.0), icon::CLOSE, 14.0, set.words.dismiss, true)
        });
        !modal.inner && !modal.should_close()
    }
}

fn switch(ui: &Ui, set: &Setter, center: Pos2, name: &str, on: bool) -> bool {
    let theme = set.theme;
    let rect = Rect::from_center_size(center, vec2(36.0, 20.0));
    let pressed = press(ui, Id::unique("switch").with(name), rect, name, Look::Drawn, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::Switch, true, on, name));
    let way = ui.ctx().animate_bool_with_time(pressed.id, on, 0.12);
    ui.painter().rect_filled(rect, 10, theme.faint.lerp_to_gamma(theme.accent, way));
    let knob = rect.left_center() + Vec2::X * (10.0 + 16.0 * way);
    ui.painter().circle_filled(knob, 7.0, theme.background.lerp_to_gamma(theme.accent_ink, way));
    pressed.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_switched_on_is_on_the_next_time() {
        let mut kept = Experiments::default();
        assert!(!kept.is_on(Experiment::Wave), "nothing is on at first");
        kept.flip(Experiment::Wave);
        let read = |text: &str| serde_json::from_str::<Experiments>(text).expect("a list of names");
        assert!(read(&serde_json::to_string(&kept).expect("a list")) == kept);
        let kept = read(r#"["score", "gone"]"#);
        assert!(kept.is_on(Experiment::Score) && !kept.is_on(Experiment::Wave));
    }
}
