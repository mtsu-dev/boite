//! Where a menu stands while it is open on a phone: at the foot, from edge to edge, over a page that waits until it is
//! closed. Elsewhere it stays by what was pressed.

use crate::{
    motion::{Comes, SLIDE, comes, takes},
    phone,
    theme::{Theme, raised},
};
use egui::{
    Area, Context, CornerRadius, Event, Id, LayerId, Margin, Order, Popup, PopupCloseBehavior, Rect, RectAlign,
    ScrollArea, Sense, Ui,
    accesskit::Action,
    containers::menu::{MenuConfig, MenuState},
    vec2,
};

const ROUND: u8 = 16;
/// What is over its first line, with the grip in it, and under its last.
const HEAD: i8 = 24;
const FOOT: i8 = 12;
const SIDES: i8 = 8;
/// How much of the page it hides at most.
const MOST: f32 = 0.85;
/// A pull of this much on the grip closes it.
const PULL: f32 = 40.0;

/// How wide what a menu holds is: as wide as this, or as the phone.
pub fn wide(ui: &Ui, usual: f32) -> f32 {
    if phone::is_on(ui.ctx()) { ui.available_width() } else { usual }
}

/// Shows a menu that has its place and its frame already, or takes both over on a phone. Says whether it is open.
pub fn shows(menu: Popup<'_>, inside: impl FnOnce(&mut Ui)) -> bool {
    within(menu, SIDES, inside)
}

/// The same with this much free at the sides of a sheet.
pub fn within(menu: Popup<'_>, sides: i8, inside: impl FnOnce(&mut Ui)) -> bool {
    if phone::is_on(menu.ctx()) { sheet(menu, sides, inside) } else { menu.show(inside).is_some() }
}

fn sheet(menu: Popup<'_>, sides: i8, inside: impl FnOnce(&mut Ui)) -> bool {
    let ctx = menu.ctx().clone();
    let (id, room) = (menu.get_id(), ctx.content_rect());
    let share = ctx.animate_bool_with_time_and_easing(
        id.with("rises"),
        menu.is_open(),
        takes(&ctx, SLIDE),
        egui::emath::easing::cubic_out,
    );
    let tall = menu.get_expected_size().map_or(room.height(), |size| size.y);
    let foot = Rect::from_min_size(room.left_bottom() + vec2(0.0, (1.0 - share) * tall), vec2(room.width(), 0.0));
    let round = CornerRadius { nw: ROUND, ne: ROUND, sw: 0, se: 0 };
    let margin = Margin { left: sides, right: sides, top: HEAD, bottom: FOOT };
    let frame = raised(&ctx.style_of(ctx.theme())).corner_radius(round).inner_margin(margin);
    let wide = room.width() - 2.0 * (f32::from(sides) + frame.stroke.width);
    let most = room.height() * MOST - f32::from(HEAD) - f32::from(FOOT);
    if menu.is_open() {
        waits(&ctx, id, room, share);
    }
    let menu = menu.anchor(foot).align(RectAlign::TOP_START).align_alternatives(&[]).gap(0.0).width(room.width());
    let shown = menu.frame(frame).show(|ui| {
        ui.set_width(wide);
        let head = ui.max_rect().with_max_y(ui.max_rect().top());
        grip(ui, head.with_min_y(head.top() - f32::from(HEAD)));
        ScrollArea::vertical().max_height(most).min_scrolled_height(most).show(ui, |ui| {
            ui.set_width(wide);
            inside(ui);
        });
        heeds(ui, id);
    });
    if let Some(shown) = &shown {
        // Each comes over what is there, as a dialog that it is opened from. egui may know of the menu before it knows of
        // what it darkens.
        ctx.set_sublayer(LayerId::new(Order::Foreground, id.with("under")), shown.response.layer_id);
    }
    shown.is_some()
}

/// What it is pulled down by.
fn grip(ui: &mut Ui, head: Rect) {
    let theme = Theme::of(ui.ctx());
    let mark = Rect::from_center_size(head.center_top() + vec2(0.0, 10.5), vec2(36.0, 5.0));
    ui.painter().rect_filled(mark, 2.5, theme.border);
    let pulled = ui.interact(head, ui.scope_id().with("grip"), Sense::drag());
    if pulled.total_drag_delta().is_some_and(|by| by.y > PULL) {
        ui.close();
    }
}

/// Closes it for what a reader of the screen presses in it where a finger does: egui looks at a pointer alone.
fn heeds(ui: &Ui, id: Id) {
    let pressed: Vec<_> = ui.input(|input| {
        let asked = input.events.iter().filter_map(|event| match event {
            Event::AccessKitActionRequest(asked) if asked.action == Action::Click => Some(asked.target_node),
            _ => None,
        });
        asked.collect()
    });
    if pressed.is_empty() || MenuConfig::find(ui).close_behavior != PopupCloseBehavior::CloseOnClick {
        return;
    }
    // What opened it was pressed elsewhere, and a line that leads further leaves it open.
    let is_here = ui.ctx().viewport(|viewport| {
        let mut lines = viewport.prev_pass.widgets.get_layer(ui.layer_id());
        lines.any(|line| pressed.contains(&line.id.accesskit_id()))
    });
    if is_here && MenuState::is_deepest_open_sub_menu(ui.ctx(), id) {
        ui.close();
    }
}

/// The page under it takes no finger.
fn waits(ctx: &Context, id: Id, room: Rect, share: f32) {
    let under = Area::new(id.with("under")).order(Order::Foreground).fixed_pos(room.min);
    // It darkens with the way that the menu went.
    comes(ctx, id.with("under"), Comes::AtOnce);
    under.show(ctx, |ui| {
        // A finger closes it wherever it goes, and a reader of the screen by a press here.
        if ui.allocate_rect(room, Sense::click_and_drag()).clicked() {
            Popup::close_id(ctx, id);
        }
        ui.painter().rect_filled(room, 0, Theme::of(ctx).scrim().gamma_multiply(share));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        RawInput,
        accesskit::{ActionRequest, TreeId},
    };

    /// Presses a line of an open sheet, what opens it or what it darkens, as a reader does. Says whether the sheet is open
    /// after it.
    fn is_open_after(line: &str, behavior: PopupCloseBehavior) -> bool {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let frame = |pressed: Option<&str>| {
            let ids = ctx.data(|data| data.get_temp::<Vec<(String, Id)>>(Id::NULL)).unwrap_or_default();
            let asked = pressed.map(|name| ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: ids.iter().find(|(one, _)| one == name).expect("it is not there").1.accesskit_id(),
                data: None,
            });
            let events = asked.into_iter().map(Event::AccessKitActionRequest).collect();
            let mut is_open = false;
            let output = ctx.run_ui(RawInput { events, ..RawInput::default() }, |ui| {
                let button = ui.button("Opens");
                let mut ids = vec![("Opens".to_owned(), button.id)];
                let menu = Popup::menu(&button).close_behavior(behavior);
                let id = menu.get_id();
                sheet(menu, SIDES, |ui| {
                    ids.push(("Chooses".to_owned(), ui.button("Chooses").id));
                    let further = ui.button("Leads");
                    if further.clicked() {
                        MenuState::mark_shown(ui.ctx(), further.id);
                        MenuState::from_ui(ui, |state, _| state.open_item = Some(further.id));
                    }
                    ids.push(("Leads".to_owned(), further.id));
                });
                let under = LayerId::new(Order::Foreground, id.with("under"));
                ui.ctx().viewport(|viewport| {
                    let darkened = viewport.this_pass.widgets.get_layer(under).filter(|one| one.sense.is_focusable());
                    ids.extend(darkened.map(|one| ("Close".to_owned(), one.id)));
                });
                is_open = Popup::is_id_open(ui.ctx(), id);
                ui.data_mut(|data| data.insert_temp(Id::NULL, ids));
            });
            output.drop_without_applying_deltas();
            is_open
        };
        frame(None);
        frame(Some("Opens"));
        assert!(frame(None), "what opened it closed it");
        frame(Some(line));
        frame(None)
    }

    #[test]
    fn a_reader_closes_a_menu_by_what_a_finger_closes_it_with() {
        assert!(!is_open_after("Close", PopupCloseBehavior::CloseOnClick));
        assert!(!is_open_after("Chooses", PopupCloseBehavior::CloseOnClick));
        assert!(is_open_after("Leads", PopupCloseBehavior::CloseOnClick), "it leads further");
        assert!(is_open_after("Chooses", PopupCloseBehavior::CloseOnClickOutside), "it stays");
    }

    #[test]
    fn a_sheet_is_over_the_dialog_that_it_is_opened_from_and_so_is_what_it_darkens() {
        let ctx = Context::default();
        let (name, room) = (Id::unique("sheet"), Rect::from_min_size(egui::Pos2::ZERO, vec2(100.0, 100.0)));
        let dialog = || egui::Modal::new(Id::unique("dialog"));
        let mut comes = |(is_sheet, is_open): (bool, bool)| {
            let input = RawInput { screen_rect: Some(room), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                dialog().show(ui.ctx(), |ui| {
                    let menu = Popup::new(name, ui.ctx().clone(), room, ui.layer_id());
                    let menu = menu.open(is_open);
                    let inside = |ui: &mut Ui| drop(ui.label("One"));
                    if is_sheet { sheet(menu, SIDES, inside) } else { menu.show(inside).is_some() }
                });
            });
            output.drop_without_applying_deltas();
            let layers: Vec<_> = ctx.memory(|memory| memory.layer_ids().collect());
            let at = |id: Id| layers.iter().position(|one| *one == LayerId::new(Order::Foreground, id));
            let all = [dialog().area.layer().id, name.with("under"), name].map(at);
            assert!(!is_open || !is_sheet || all.is_sorted() && all.iter().all(Option::is_some), "{all:?}");
        };
        [(false, true), (true, true), (true, true), (true, false), (true, true), (true, true)]
            .into_iter()
            .for_each(&mut comes);
    }
}
