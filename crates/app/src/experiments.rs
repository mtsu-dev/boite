//! What may become part of the window one day. Each is off until a person switches it on, and costs nothing until then.

use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, icon_button, press},
    theme::{Face, RADIUS_LG, TEXT_META, TEXT_TITLE, Theme, icon},
};
use egui::{Align2, Context, Frame, Id, Modal, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path};

const FILE: &str = "experiments.json";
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Experiments(HashSet<Experiment>);

impl Experiments {
    /// As the person left them. One that this build no longer has is not on.
    pub fn read(folder: &Path) -> Self {
        let kept = fs::read(folder.join(FILE)).unwrap_or_default();
        let kept: Vec<serde_json::Value> = serde_json::from_slice(&kept).unwrap_or_default();
        Self(kept.into_iter().filter_map(|name| serde_json::from_value(name).ok()).collect())
    }

    pub fn is_on(&self, one: Experiment) -> bool {
        self.0.contains(&one)
    }

    pub fn turn(&mut self, one: Experiment, folder: &Path) -> anyhow::Result<()> {
        if !self.0.remove(&one) {
            self.0.insert(one);
        }
        Ok(fs::write(folder.join(FILE), serde_json::to_vec(self)?)?)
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
        let folder = std::env::temp_dir().join(format!("boite-experiments-{}", api::ThreadId::new()));
        fs::create_dir_all(&folder).expect("a folder of its own");
        let mut kept = Experiments::read(&folder);
        assert!(!kept.is_on(Experiment::Wave), "nothing is on at first");
        kept.turn(Experiment::Wave, &folder).expect("a file it can write");
        assert_eq!(Experiments::read(&folder), kept);
        fs::write(folder.join(FILE), r#"["score", "gone"]"#).expect("a file it can write");
        kept = Experiments::read(&folder);
        assert!(kept.is_on(Experiment::Score) && !kept.is_on(Experiment::Wave));
        fs::remove_dir_all(&folder).expect("its folder");
    }
}
