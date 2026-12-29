//! What the foot of the list opens over itself, and what it shows there: how full something is, a word on a ground.

use crate::{
    app::Order,
    edge::{Pull, pull},
    menu,
    motion::takes,
    phone,
    sheet::{Look, Setter, press, turning},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, Frame, Id, Margin, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Role, ScrollArea, Sense,
    Ui, WidgetInfo, pos2, vec2,
};
use serde::{Deserialize, Serialize};

const RESIZE: Text = Text(
    "Resize the height. Double-click for the usual one.",
    "Changer la hauteur. Double-cliquez pour revenir à celle d'origine.",
);
/// The tallest one is before a person pulls it, and the shortest they can make it.
const USUAL: f32 = 460.0;
const SHORTEST: f32 = 180.0;
const HEAD: f32 = 41.0;
const FOOT: f32 = 40.0;
/// From its button, and from the top of the window.
const OVER: f32 = 8.0;
const FREE: f32 = 12.0;
/// From the list, for the one that opens beside it.
const BESIDE: f32 = 6.0;
/// What a hand takes of its upper edge.
const GRIP: f32 = 8.0;

/// Those whose height a person sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pulled {
    Limits,
    Today,
}

/// How tall a person made each of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Talls {
    limits: Option<f32>,
    today: Option<f32>,
}

impl Talls {
    pub const fn of(&mut self, which: Pulled) -> &mut Option<f32> {
        match which {
            Pulled::Limits => &mut self.limits,
            Pulled::Today => &mut self.today,
        }
    }
}

/// Says where the list ends. The limits open past it, over the conversation: over the projects they hide what a person
/// chooses there.
pub fn list_ends(ui: &Ui, right: f32) {
    ui.data_mut(|data| data.insert_temp(Id::unique("the list ends"), right));
}

/// How tall one is at most over a button that is this far under the top of the window.
fn most(chosen: Option<f32>, top: f32) -> f32 {
    let room = tallest(top);
    chosen.filter(|tall| tall.is_finite()).unwrap_or(USUAL).clamp(SHORTEST, room)
}

/// Opens what hangs from a button of the foot, which draws all of it: over the button, or `beside` the list with its foot
/// at that of the button. What draws it hears how much room there is.
pub fn hang(button: &Response, wide: f32, beside: bool, inside: impl FnOnce(&mut Ui, f32)) {
    let room = button.ctx.content_rect();
    let end = button.ctx.data(|data| data.get_temp::<f32>(Id::unique("the list ends"))).filter(|_| beside);
    // In a window with no room there it stands over its button as the others.
    let end = end.filter(|end| end + BESIDE + wide + FREE <= room.right());
    // The bar at the top has the same buttons.
    let is_under = end.is_none() && button.rect.center().y < room.center().y;
    let popup = match end {
        Some(end) => {
            let list = button.rect.with_max_x(end.max(button.rect.right()));
            menu::fixed(Popup::menu(button).anchor(list), button).align(RectAlign::RIGHT_END).gap(BESIDE)
        }
        None if is_under => menu::fixed(Popup::menu(button), button).align(RectAlign::BOTTOM_END).gap(OVER),
        None => menu::fixed(Popup::menu(button), button).align(RectAlign::TOP_END).gap(OVER),
    };
    let above = match end {
        // Its foot is at that of its button.
        Some(_) => button.rect.bottom() + OVER - room.top(),
        None if is_under => room.bottom() - button.rect.bottom(),
        None => button.rect.top() - room.top(),
    };
    let frame = Frame::popup(&button.ctx.style_of(button.ctx.theme())).corner_radius(RADIUS_LG).inner_margin(0);
    popup.frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| inside(ui, above));
}

/// What hangs above its button does so by the height it had: another one is drawn again before it is seen.
pub fn settles(ui: &Ui) {
    let (id, tall) = (ui.scope_id().with("tall"), ui.min_rect().height());
    if ui.data(|data| data.get_temp::<f32>(id)).is_none_or(|before| (before - tall).abs() > 0.1) {
        ui.data_mut(|data| data.insert_temp(id, tall));
        ui.ctx().request_discard("a popover of another height");
    }
}

/// How tall what hangs there may be, with this much room.
pub fn tallest(above: f32) -> f32 {
    (above - OVER - FREE).max(SHORTEST)
}

/// A title, what it holds, and the way to the page that says it all.
pub struct Popover<'a> {
    pub mark: char,
    pub title: &'a str,
    pub wide: f32,
    /// What the button at its end does, with the sign it has.
    pub end: Option<(char, &'a str, Order)>,
    /// The one before it, the same way.
    pub near: Option<(char, &'a str, Order)>,
    pub foot: Option<(&'a str, Order)>,
    /// What that button does is being done: its sign turns.
    pub busy: bool,
    /// Its upper edge can be pulled, and how tall it was made.
    pub pulled: Option<(Pulled, Talls)>,
}

impl Popover<'_> {
    pub fn show(
        self,
        button: &Response,
        set: &Setter,
        orders: &mut Vec<Order>,
        inside: impl FnOnce(&mut Ui, &mut Vec<Order>),
    ) {
        if phone::is_on(&button.ctx) {
            let menu = Popup::menu(button).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
            let most = (button.ctx.content_rect().height() * 0.7 - HEAD - FOOT).max(SHORTEST);
            menu::shows(menu, |ui| {
                let wide = ui.available_width();
                Self { wide, ..self }.fill(ui, set, most, orders, inside);
            });
            return;
        }
        let beside = matches!(self.pulled, Some((Pulled::Limits, _)));
        hang(button, self.wide, beside, |ui, above| {
            let foot = if self.foot.is_some() { FOOT } else { 0.0 };
            let chosen = self.pulled.and_then(|(which, mut talls)| *talls.of(which));
            // Two more for the lines around it, and eight for what is around what it holds.
            let around = HEAD + foot + 10.0;
            let most = most(chosen, above) - around;
            // By itself it would keep the height of the room it had before it was pulled.
            ui.set_max_height(most + around);
            let (edge, pulled) = (ui.max_rect().left_top(), self.pulled);
            let grip = Rect::from_min_size(edge - vec2(0.0, GRIP / 2.0), vec2(self.wide, GRIP));
            // The buttons of its head come after, over it.
            let pull = pulled.map(|(which, _)| {
                ui.set_clip_rect(ui.clip_rect().expand(GRIP));
                (which, pull(ui, set.theme, ui.scope_id().with("edge"), grip, set.words.say(RESIZE)))
            });
            self.fill(ui, set, most, orders, inside);
            let tall = ui.min_rect().height();
            match pull {
                Some((which, Pull { back: true, .. })) => orders.push(Order::Tall(which, None)),
                // From what is seen: a short list is no taller than its lines.
                Some((which, Pull { by, .. })) if by != 0.0 => {
                    orders.push(Order::Tall(which, Some(self::most(Some(tall + 2.0 + by), above))));
                }
                _ => {}
            }
        });
    }

    /// The same in a place that is already there, whose middle has this height at most.
    pub fn fill(
        self,
        ui: &mut Ui,
        set: &Setter,
        most: f32,
        orders: &mut Vec<Order>,
        inside: impl FnOnce(&mut Ui, &mut Vec<Order>),
    ) {
        let (theme, wide) = (set.theme, self.wide);
        ui.set_width(wide);
        let head = ui.allocate_exact_size(vec2(wide, HEAD), Sense::hover()).0;
        let mark = set.icon(self.mark, 17.0, theme.muted);
        ui.painter().galley(pos2(head.left() + 12.0, head.center().y - mark.size().y / 2.0), mark, theme.muted);
        let title = set.line(self.title, Theme::text(Face::Title, TEXT_META, theme.foreground), wide - 120.0);
        let at = pos2(head.left() + 35.0, head.center().y - title.size().y / 2.0);
        ui.painter().galley(at, title, theme.foreground);
        if let Some((sign, name, order)) = self.near
            && turning(ui, set, head.right_center() - vec2(56.0, 0.0), (sign, 16.0), name, false)
        {
            orders.push(order);
        }
        if let Some((sign, name, order)) = self.end
            && turning(ui, set, head.right_center() - vec2(26.0, 0.0), (sign, 16.0), name, self.busy)
        {
            orders.push(order);
            if sign == icon::CLOSE {
                ui.close();
            }
        }
        ui.painter().hline(head.x_range(), head.bottom(), Theme::hairline(theme.border));
        Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
            ScrollArea::vertical().max_height(most).show(ui, |ui| inside(ui, orders));
        });
        settles(ui);
        let Some((name, order)) = self.foot else {
            return;
        };
        let foot = ui.allocate_exact_size(vec2(wide, FOOT), Sense::hover()).0;
        ui.painter().hline(foot.x_range(), foot.top(), Theme::hairline(theme.border));
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), wide - 60.0);
        let place = Rect::from_min_size(foot.min + vec2(8.0, 5.0), vec2(name.size().x + 42.0, 30.0));
        if press(ui, ui.scope_id().with("foot"), place, name.text(), Look::Bare, theme).clicked() {
            orders.push(order);
            ui.close();
        }
        let mark = set.icon(icon::SLIDERS, 15.0, theme.foreground);
        ui.painter().galley(place.left_center() + vec2(8.0, -mark.size().y / 2.0), mark, theme.foreground);
        ui.painter().galley(place.left_center() + vec2(30.0, -name.size().y / 2.0), name, theme.foreground);
    }
}

/// How full something is, on a track in this place.
pub fn meter(ui: &Ui, theme: &Theme, place: Rect, share: f32, ink: Color32, name: &str) {
    let said = named(ui, place, name);
    let share = ui.ctx().animate_value_with_time(said.id, share.clamp(0.0, 1.0), takes(ui.ctx(), 0.22));
    full(ui, place, share, (theme.surface_3, ink));
}

/// The same for what is read again and again: it is at its new place at once, and no frame is drawn between two numbers.
pub fn read_meter(ui: &Ui, theme: &Theme, place: Rect, share: f32, ink: Color32, name: &str) {
    named(ui, place, name);
    full(ui, place, share.clamp(0.0, 1.0), (theme.surface_3, ink));
}

fn named(ui: &Ui, place: Rect, name: &str) -> Response {
    let said = ui.interact(place, ui.scope_id().with(("meter", name)), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, name));
    said
}

pub fn full(ui: &Ui, place: Rect, share: f32, (ground, ink): (Color32, Color32)) {
    ui.painter().rect_filled(place, RADIUS_SM, ground);
    let full = Rect::from_min_size(place.min, vec2(place.width() * share, place.height()));
    ui.painter().rect_filled(full, RADIUS_SM, ink);
}

/// A word on a ground of its own beside a name. Gives where it ends.
pub fn tag(ui: &Ui, set: &Setter, left: egui::Pos2, text: &str, ink: Color32) -> f32 {
    let text = set.line(text, Theme::text(Face::Medium, TEXT_META, ink), 220.0);
    let place = Align2::LEFT_CENTER.anchor_size(left, text.size() + vec2(12.0, 2.0));
    ui.painter().rect_filled(place, RADIUS_SM, set.theme.active);
    ui.painter().galley(place.min + vec2(6.0, 1.0), text, ink);
    place.right()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};

    #[test]
    fn it_has_its_usual_height_until_a_person_pulls_it_and_stays_in_the_window() {
        assert_eq!(most(None, 1300.0), USUAL);
        assert_eq!(most(None, 320.0), 300.0, "what is over the button");
        assert_eq!(most(Some(900.0), 1300.0), 900.0);
        assert_eq!(most(Some(900.0), 700.0), 680.0, "a smaller window");
        assert_eq!(most(Some(20.0), 1300.0), SHORTEST);
        assert_eq!(most(Some(f32::NAN), 1300.0), USUAL);
    }

    /// Whether another frame is asked for once what is drawn went from a tenth to a half.
    fn moves(meter: impl Fn(&Ui, f32)) -> bool {
        let ctx = Context::default();
        let frame = |share| {
            let mut frame = ctx.run_ui(RawInput::default(), |ui| meter(ui, share));
            frame.textures_delta.clear();
        };
        (0..4).for_each(|_| frame(0.1));
        assert!(!ctx.has_requested_repaint(), "nothing moves at rest");
        frame(0.5);
        ctx.has_requested_repaint()
    }

    #[test]
    fn a_meter_that_is_read_again_draws_nothing_between_two_numbers() {
        let theme = |ui: &Ui| Theme::of(ui.ctx());
        let place = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 6.0));
        assert!(moves(|ui, share| meter(ui, &theme(ui), place, share, Color32::WHITE, "one")), "the others glide");
        assert!(!moves(|ui, share| read_meter(ui, &theme(ui), place, share, Color32::WHITE, "one")));
    }
}
