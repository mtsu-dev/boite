//! The lines that one line of a menu leads to. Elsewhere they open beside it. In a sheet of a phone they take the place
//! of the ones they came from, under one that leads back.

use super::{back, rule};
use crate::{phone, sheet::Setter};
use egui::{
    Context, Id, Rect, Response, Ui, UiBuilder,
    containers::menu::{MenuState, SubMenu},
};

/// The lines a person went through in a sheet, and what they are called.
type Way = Vec<(Id, String)>;

/// Where the sheet that is being drawn puts its lines.
#[derive(Clone, Copy)]
struct Stage {
    sheet: Id,
    place: Rect,
    clip: Rect,
    /// How many of the lines of the way were met.
    level: usize,
    /// What the lines of the last one take.
    taken: Option<Rect>,
}

fn stage() -> Id {
    Id::unique("the sheet that is drawn")
}

fn way(ctx: &Context, sheet: Id) -> Way {
    ctx.data(|data| data.get_temp(sheet.with("way"))).unwrap_or_default()
}

fn goes(ctx: &Context, sheet: Id, way: Way) {
    ctx.data_mut(|data| data.insert_temp(sheet.with("way"), way));
    ctx.request_repaint();
}

/// What was pressed last, and its name: a sheet and a level of one are called after what opened them.
pub fn pressed(ctx: &Context) -> Option<(Id, String)> {
    ctx.data(|data| data.get_temp(Id::unique("pressed last")))
}

pub fn presses(ctx: &Context, id: Id, name: &str) {
    ctx.data_mut(|data| data.insert_temp(Id::unique("pressed last"), (id, name.to_owned())));
}

/// Forgets how far a person went in a sheet that is closed.
pub fn leaves(ctx: &Context, sheet: Id) {
    ctx.data_mut(|data| data.remove::<Way>(sheet.with("way")));
}

/// Draws the lines of a sheet, or those that the person went to from them.
pub fn stages(ui: &mut Ui, sheet: Id, title: impl FnOnce(&mut Ui), inside: impl FnOnce(&mut Ui)) {
    let ctx = ui.ctx().clone();
    let lines = || UiBuilder::new().id_salt("lines");
    if way(&ctx, sheet).is_empty() {
        title(ui);
    }
    let (place, clip) = (ui.available_rect_before_wrap(), ui.clip_rect());
    let begun = Stage { sheet, place, clip, level: 0, taken: None };
    ctx.data_mut(|data| data.insert_temp(stage(), begun));
    if way(&ctx, sheet).is_empty() {
        ui.scope_builder(lines(), inside);
    } else {
        // They are gone through all the same, for the one that leads to what shows.
        let mut unseen = ui.new_child(lines().max_rect(place));
        unseen.set_clip_rect(Rect::NOTHING);
        inside(&mut unseen);
        match ctx.data(|data| data.get_temp::<Stage>(stage())).and_then(|stage| stage.taken) {
            Some(taken) => drop(ui.allocate_rect(taken, egui::Sense::hover())),
            // It is no more.
            None => goes(&ctx, sheet, Way::new()),
        }
    }
    ctx.data_mut(|data| data.remove::<Stage>(stage()));
}

/// Opens lines from one of a menu.
pub fn further(ui: &mut Ui, set: &Setter, line: &Response, inside: impl FnOnce(&mut Ui)) {
    let ctx = ui.ctx().clone();
    let begun = ctx.data(|data| data.get_temp::<Stage>(stage())).filter(|_| phone::is_on(&ctx));
    let Some(on) = begun else {
        SubMenu::new().show(ui, line, inside);
        return;
    };
    let mut way = way(&ctx, on.sheet);
    if line.clicked() {
        stays(ui, line.id);
        let name = pressed(&ctx).filter(|(id, _)| *id == line.id).map_or_else(String::new, |(_, name)| name);
        way.push((line.id, name));
        return goes(&ctx, on.sheet, way);
    }
    if way.get(on.level).is_none_or(|(id, _)| *id != line.id) {
        return;
    }
    let is_last = on.level + 1 == way.len();
    ctx.data_mut(|data| data.insert_temp(stage(), Stage { level: on.level + 1, ..on }));
    let mut shown = ui.new_child(UiBuilder::new().id_salt(line.id).max_rect(on.place));
    shown.set_clip_rect(if is_last { on.clip } else { Rect::NOTHING });
    if is_last {
        let name = way.last().map_or("", |(_, name)| name);
        let leads = back(&mut shown, set, name);
        rule(&mut shown, set);
        if leads.clicked() {
            stays(&shown, leads.id);
            way.pop();
            goes(&ctx, on.sheet, way);
        }
    }
    inside(&mut shown);
    let deeper = ctx.data(|data| data.get_temp::<Stage>(stage())).and_then(|stage| stage.taken);
    let taken = if is_last { Some(shown.min_rect()) } else { deeper };
    ctx.data_mut(|data| data.insert_temp(stage(), Stage { taken, ..on }));
}

/// A menu closes once it is pressed, unless another one of it is open: it takes this line for one.
fn stays(ui: &Ui, line: Id) {
    MenuState::mark_shown(ui.ctx(), line);
    MenuState::from_ui(ui, |state, _| state.open_item = Some(line));
}
