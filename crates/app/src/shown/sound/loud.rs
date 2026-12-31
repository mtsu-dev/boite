//! How loud what is heard here is: a speaker that mutes it, and a short line beside it. One choice for every sound of the
//! window, kept from one day to the next.

use crate::{
    app::Order,
    sheet::{Look, Setter, press, ring, steps},
    texts::Text,
    theme::icon,
};
use egui::{Color32, Context, Id, Key, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
};

const KEY: &str = "window.loud";
const MUTE: Text = Text("Mute", "Couper le son");
const UNMUTE: Text = Text("Unmute", "Remettre le son");
const VOLUME: Text = Text("Volume", "Volume");
const MOST: u8 = 100;
/// The room of the speaker, and of the line beside it with its margins.
const SPEAKER: f32 = 28.0;
const LINE: f32 = 56.0;
const AROUND: f32 = 8.0;
/// Under this width what plays keeps its own line long, and only the speaker is there.
const NARROW: f32 = 320.0;

/// What the person chose, in percent. A level of nothing is muted as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Loud {
    pub level: u8,
    pub muted: bool,
}

impl Default for Loud {
    fn default() -> Self {
        Self { level: MOST, muted: false }
    }
}

impl Loud {
    const fn is_quiet(self) -> bool {
        self.muted || self.level == 0
    }

    /// Muted, or heard again. One that was pulled down to nothing comes back to be heard.
    const fn turned(self) -> Self {
        let level = if self.is_quiet() && self.level == 0 { MOST } else { self.level };
        Self { level, muted: !self.is_quiet() }
    }
}

/// The same where the thread of the speakers reads it, while the person still moves it.
#[derive(Default)]
pub struct Volume {
    /// What is missing to the loudest.
    less: AtomicU8,
    muted: AtomicBool,
}

impl Volume {
    fn now(&self) -> Loud {
        Loud { level: MOST - self.less.load(Relaxed).min(MOST), muted: self.muted.load(Relaxed) }
    }

    fn put(&self, loud: Loud) {
        self.less.store(MOST - loud.level.min(MOST), Relaxed);
        self.muted.store(loud.muted, Relaxed);
    }

    /// What a sample is multiplied by. An ear hears the half of it as much more than a half.
    pub fn gain(&self) -> f32 {
        let Loud { level, muted } = self.now();
        if muted { 0.0 } else { (f32::from(level) / f32::from(MOST)).powi(2) }
    }
}

pub fn volume(ctx: &Context) -> Arc<Volume> {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Arc<Volume>>(Id::unique("how loud it is")).clone())
}

/// Has what is heard as loud as it was kept.
pub fn wear(ctx: &Context, loud: Loud) {
    volume(ctx).put(loud);
}

/// Mutes it, or has it heard again, as its speaker does.
pub fn turn(ctx: &Context, orders: &mut Vec<Order>) {
    let volume = volume(ctx);
    keep(ctx, &volume, volume.now().turned(), orders);
}

fn keep(ctx: &Context, volume: &Volume, loud: Loud, orders: &mut Vec<Order>) {
    volume.put(loud);
    orders.push(Order::Set(KEY, json!(loud)));
    ctx.request_repaint();
}

/// Draws it from this point leftwards, in the middle of a line this wide. Returns where it begins.
pub fn show(ui: &Ui, set: &Setter, id: Id, (end, wide): (Pos2, f32), ink: Color32, orders: &mut Vec<Order>) -> f32 {
    let (theme, words, volume) = (set.theme, set.words, volume(ui.ctx()));
    let (mut left, mut now) = (end.x, volume.now());
    let is_quiet = now.is_quiet();
    let mut chosen = None;
    if wide >= NARROW {
        let line = Rect::from_min_max(pos2(left - AROUND - LINE, end.y - 2.0), pos2(left - AROUND, end.y + 2.0));
        let level = if is_quiet { 0 } else { now.level };
        let part = f32::from(level) / f32::from(MOST);
        ui.painter().rect_filled(line, 2, theme.surface_3);
        let knob = pos2(line.left() + LINE * part, end.y);
        ui.painter().rect_filled(line.with_max_x(knob.x), 2, ink);
        ui.painter().circle_filled(knob, 5.0, ink);
        let said = ui.interact(line.expand2(vec2(6.0, 10.0)), id.with("level"), Sense::click_and_drag());
        said.widget_info(|| WidgetInfo {
            value: Some(f64::from(level)),
            ..WidgetInfo::labeled(Role::Slider, true, words.say(VOLUME))
        });
        if let Some(at) = said.interact_pointer_pos() {
            let part = ((at.x - line.left()) / LINE).clamp(0.0, 1.0);
            now = Loud { level: (part * f32::from(MOST)).round() as u8, muted: false };
            // It is heard on the way, and kept once it is let go.
            volume.put(now);
            chosen = (said.drag_stopped() || said.clicked()).then_some(now);
        }
        let asked = steps(ui, &said, Some(0.0..=f64::from(MOST)));
        if asked != 0 {
            let level = (isize::from(level) + 5 * asked).clamp(0, isize::from(MOST)) as u8;
            chosen = Some(Loud { level, muted: false });
        }
        if said.has_focus() {
            ring(ui, line.expand(6.0), theme);
            let [up, down] = [Key::ArrowRight, Key::ArrowLeft].map(|key| ui.input(|input| input.key_pressed(key)));
            if up != down {
                let level = if up { (level + 5).min(MOST) } else { level.saturating_sub(5) };
                chosen = Some(Loud { level, muted: false });
            }
        }
        left = line.left() - AROUND;
    }
    let button = Rect::from_center_size(pos2(left - SPEAKER / 2.0, end.y), Vec2::splat(SPEAKER));
    let name = words.say(if is_quiet { UNMUTE } else { MUTE });
    if press(ui, id.with("muted"), button, name, Look::Bare, theme).on_hover_text(name).clicked() {
        chosen = Some(now.turned());
    }
    if is_quiet {
        let mark = set.icon(icon::VOLUME_X, 16.0, ink);
        ui.painter().galley(button.center() - mark.size() / 2.0, mark, ink);
    } else {
        speaker(ui, button.center(), if now.level < 50 { 1 } else { 2 }, ink);
    }
    if let Some(chosen) = chosen {
        keep(ui.ctx(), &volume, chosen, orders);
    }
    button.left()
}

/// A speaker with so many waves before it. The letters of the window have only the one that is not heard.
fn speaker(ui: &Ui, center: Pos2, waves: usize, ink: Color32) {
    const SIZE: f32 = 16.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * (SIZE / 24.0);
    let stroke = Stroke::new(SIZE / 24.0 * 1.75, ink);
    let body = [(11.0, 4.5), (6.0, 8.0), (2.5, 8.0), (2.5, 16.0), (6.0, 16.0), (11.0, 19.5)];
    ui.painter().add(Shape::closed_line(body.map(|(x, y)| at(x, y)).to_vec(), stroke));
    for (from, reach) in [(12.5, 5.0), (13.0, 9.0)].into_iter().take(waves) {
        let arc = (-4_i8..=4).map(|step| {
            let turn = f32::from(step) / 4.0 * 0.72;
            at(from + reach * turn.cos(), 12.0 + reach * turn.sin())
        });
        ui.painter().add(Shape::line(arc.collect(), stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_is_as_loud_as_it_was_chosen() {
        let volume = Volume::default();
        assert_eq!((volume.now(), volume.gain()), (Loud::default(), 1.0), "whole until someone chose");
        volume.put(Loud { level: 50, muted: false });
        assert_eq!(volume.gain(), 0.25);
        volume.put(Loud { level: 50, muted: true });
        assert_eq!((volume.now().level, volume.gain()), (50, 0.0), "it comes back as loud as it was");
        volume.put(Loud { level: 0, muted: false });
        assert_eq!(volume.gain(), 0.0);
        assert_eq!(volume.now().turned(), Loud::default(), "nothing at all comes back whole");
        assert_eq!(Loud { level: 50, muted: false }.turned().turned(), Loud { level: 50, muted: false });
        // A file that a person wrote in can say any number.
        volume.put(Loud { level: 250, muted: false });
        assert_eq!(volume.gain(), 1.0);
    }
}
