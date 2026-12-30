//! Leaving by the keyboard: the key is held, or pressed twice, so that no slip of a finger closes the window.

use crate::{
    chords::here,
    sheet::Setter,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, TITLEBAR, Theme},
};
use egui::{Area, Id, Key, Modifiers, Order, Rect, Sense, StrokeKind, Ui, WidgetInfo, accesskit::Role, pos2, vec2};

const HOLDS: f64 = 1.2;
const TWICE: f64 = 0.5;
const HOLD: Text = Text("Hold Ctrl+Q to quit", "Maintenez Ctrl+Q pour quitter");
const OR_TWICE: Text = Text("or press it twice", "ou appuyez deux fois");

#[derive(Default)]
pub struct Hold {
    /// Since when it is held, and when it was last let go.
    since: Option<f64>,
    left: Option<f64>,
    /// It did what it is for, until it is let go.
    spent: bool,
}

impl Hold {
    /// Whether they want to leave.
    pub fn hears(&mut self, ui: &Ui) -> bool {
        let (held, now, focused) = ui.input_mut(|input| {
            input.consume_key(Modifiers::COMMAND, Key::Q);
            (input.key_down(Key::Q) && input.modifiers.command_only(), input.time, input.focused)
        });
        if !held || !focused {
            self.left = self.since.take().and(focused.then_some(now)).or(self.left.filter(|_| focused));
            self.spent = false;
            return false;
        }
        if self.spent {
            return false;
        }
        let twice = self.since.is_none() && self.left.take().is_some_and(|left| now - left <= TWICE);
        let since = *self.since.get_or_insert(now);
        self.spent = twice || now - since >= HOLDS;
        if self.spent {
            self.since = None;
        }
        self.spent
    }

    /// What it takes, while it is held, and how much is left of it. It goes under what already stands there.
    pub fn show(&self, set: &Setter, under: f32) {
        let Some(since) = self.since else { return };
        let (theme, words) = (set.theme, set.words);
        let held = here(words.say(HOLD));
        let share = ((set.ctx.input(|input| input.time) - since) / HOLDS).clamp(0.0, 1.0) as f32;
        let does = set.line(&held, Theme::text(Face::Title, TEXT_BODY, theme.foreground), f32::INFINITY);
        let or = set.line(words.say(OR_TWICE), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let size = vec2(does.size().x + or.size().x + 32.0, does.size().y + 26.0);
        let all = set.ctx.content_rect();
        let place = Rect::from_min_size(pos2(all.center().x - size.x / 2.0, (TITLEBAR + 12.0).max(under + 8.0)), size);
        Area::new(Id::unique("quit hint")).order(Order::Tooltip).fixed_pos(place.min).show(set.ctx, |ui| {
            let told = ui.allocate_rect(place, Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &held));
            let paint = ui.painter();
            paint.add(theme.shadow().as_shape(place, RADIUS_LG));
            paint.rect(place, RADIUS_LG, theme.overlay(), Theme::hairline(theme.edge), StrokeKind::Inside);
            let at = place.min + vec2(12.0, 8.0);
            let beside = pos2(at.x + does.size().x + 8.0, at.y + does.size().y - or.size().y - 1.0);
            let foot = at.y + does.size().y + 6.0;
            paint.galley(at, does, theme.foreground);
            paint.galley(beside, or, theme.muted);
            let bar = Rect::from_min_size(pos2(at.x, foot), vec2((place.width() - 24.0) * share, 2.0));
            paint.rect_filled(bar, 1, theme.foreground);
        });
        set.ctx.request_repaint();
    }
}
