//! What the foot of the list opens over itself, and what it shows there: how full something is, a word on a ground.

use crate::{
    app::Order,
    sheet::{Look, Setter, icon_button, press},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, Frame, Margin, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Role, ScrollArea, Sense, Ui,
    WidgetInfo, pos2, vec2,
};

/// A title, what it holds, and the way to the page that says it all.
pub struct Popover<'a> {
    pub mark: char,
    pub title: &'a str,
    pub wide: f32,
    /// Asks for all of it again.
    pub again: Option<(&'a str, Order)>,
    pub foot: Option<(&'a str, Order)>,
}

impl Popover<'_> {
    pub fn show(
        self,
        button: &Response,
        set: &Setter,
        orders: &mut Vec<Order>,
        inside: impl FnOnce(&mut Ui, &mut Vec<Order>),
    ) {
        let (theme, wide) = (set.theme, self.wide);
        let popup = Popup::menu(button).align(RectAlign::TOP_END).gap(8.0);
        let frame = Frame::popup(&button.ctx.style_of(button.ctx.theme())).corner_radius(RADIUS_LG).inner_margin(0);
        popup.frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(wide);
            let head = ui.allocate_exact_size(vec2(wide, 41.0), Sense::hover()).0;
            let mark = set.icon(self.mark, 17.0, theme.muted);
            ui.painter().galley(pos2(head.left() + 12.0, head.center().y - mark.size().y / 2.0), mark, theme.muted);
            let title = set.line(self.title, Theme::text(Face::Title, TEXT_META, theme.foreground), wide - 120.0);
            let at = pos2(head.left() + 35.0, head.center().y - title.size().y / 2.0);
            ui.painter().galley(at, title, theme.foreground);
            if let Some((name, order)) = self.again
                && icon_button(ui, set, head.right_center() - vec2(26.0, 0.0), icon::REFRESH, 16.0, name, true)
            {
                orders.push(order);
            }
            ui.painter().hline(head.x_range(), head.bottom(), Theme::hairline(theme.border));
            let most = ui.ctx().content_rect().height() - 160.0;
            Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                ScrollArea::vertical().max_height(most).show(ui, |ui| inside(ui, orders));
            });
            // It hangs above its button by the height it had: another one is drawn again before it is seen.
            let (id, tall) = (ui.scope_id().with("tall"), ui.min_rect().height());
            if ui.data(|data| data.get_temp(id)) != Some(tall) {
                ui.data_mut(|data| data.insert_temp(id, tall));
                ui.ctx().request_discard("a popover of another height");
            }
            let Some((name, order)) = self.foot else {
                return;
            };
            let foot = ui.allocate_exact_size(vec2(wide, 40.0), Sense::hover()).0;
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
        });
    }
}

/// How full something is, on a track in this place.
pub fn meter(ui: &Ui, theme: &Theme, place: Rect, share: f32, ink: Color32, name: &str) {
    let said = ui.interact(place, ui.scope_id().with(("meter", name)), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, name));
    ui.painter().rect_filled(place, RADIUS_SM, theme.surface_3);
    let share = ui.ctx().animate_value_with_time(said.id, share.clamp(0.0, 1.0), 0.22);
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
