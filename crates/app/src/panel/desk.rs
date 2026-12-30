//! What a mochi does: what it is at now, its day, what it has not finished, and the conversations on its desk, those it
//! began as those it follows.

mod now;
mod work;

use super::{
    Asks, Pane,
    page::{Page, Rows},
};
use crate::{
    app::{Order, View},
    mochis::Here,
    phone,
    sheet::{Look, Setter, Sheet, meta},
    theme::{Face, TEXT_META, Theme},
};
use api::{
    mochis::{GetConfig, MochiParams, Who},
    notebooks::{Item, ListItems, ListItemsParams},
};
use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

/// How far what it says stays from the sides, and how much is left over the first part of it and between two.
pub(super) const SIDE: f32 = 20.0;
const TOP: f32 = 22.0;
pub(super) const APART: f32 = 34.0;
/// How tall what heads a part is.
pub(super) const LABEL: f32 = 28.0;
/// Between two lines of a part.
pub(super) const GAP: f32 = 6.0;

#[derive(Default)]
pub struct Desk {
    page: Page,
    revision: u64,
    items: Vec<Item>,
    budget: Option<f64>,
    /// The last change of what its turn did, when that was laid out.
    did: u64,
}

impl Pane for Desk {
    fn ask(&mut self, asks: &Asks) {
        let who = Who { thread_id: Some(asks.thread), agent_id: None };
        asks.ask::<Self, ListItems>(ListItemsParams { who, waiting: None }, |pane, items, _| {
            pane.items = items.map(|items| items.items).unwrap_or_default();
            pane.revision += 1;
        });
        let Some(here) = Here::of(asks.store, asks.thread) else {
            return;
        };
        asks.ask::<Self, GetConfig>(MochiParams { agent_id: here.profile.id }, |pane, config, _| {
            pane.budget = config.ok().and_then(|config| config.daily_budget_usd);
            pane.revision += 1;
        });
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(here) = view.mochi() else { return };
        // The rows are kept as long as the lists stand: what is done in the conversation is not one of those.
        let did = now::changed(view, &here);
        if did != self.did {
            (self.did, self.revision) = (did, self.revision + 1);
        }
        self.page.show(ui, view, self.revision, orders, |rows| {
            let mut top = TOP;
            if now::now(rows, view, &here, top) {
                top = APART;
            }
            if now::day(rows, view, &here, self.budget, top) {
                top = APART;
            }
            // The last part has less over it, and none of its lines a frame.
            work::work(rows, view, &here, &self.items, top - 6.0);
        });
    }
}

/// What heads a part, `top` under what is before it: an icon and a name. Says where the name ends.
pub(super) fn label(
    sheet: &mut Sheet,
    set: &Setter,
    (mark, name): (Option<char>, &str),
    top: f32,
    ink: Color32,
) -> f32 {
    let (mut left, middle) = (SIDE, top + LABEL / 2.0);
    if let Some(mark) = mark {
        sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), set.icon(mark, 13.0, ink));
        left += 13.0 + GAP;
    }
    let name = set.line(name, Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
    let ends = left + name.size().x;
    // As text, so that a screen reader finds it.
    sheet.text(pos2(left, middle - name.size().y / 2.0), name);
    ends
}

/// What heads a list, with how many there are in it.
fn heads(rows: &mut Rows, (mark, name): (char, &str), count: usize, top: f32) {
    let (set, mut sheet) = (rows.set, Sheet::default());
    let ink = set.theme.subtle;
    let middle = top + 10.0;
    let ends = label(&mut sheet, set, (Some(mark), name), middle - LABEL / 2.0, ink);
    if count > 0 {
        sheet.mark(Align2::LEFT_CENTER, pos2(ends + GAP, middle), meta(set, count.to_string(), ink));
    }
    sheet.size.y = top + 24.0;
    rows.named(name, sheet);
}

/// Says that there is nothing, and what makes something: a button at the end of the line, or under it without room.
pub(super) fn offers(rows: &mut Rows, view: &View, says: &str, (mark, does): (Option<char>, &str), order: Order) {
    let (set, theme) = (view.set, view.set.theme);
    let (right, mut sheet) = (rows.wide - SIDE, Sheet::default());
    let said = set.text(says, Theme::text(Face::Text, TEXT_META, theme.muted), right - SIDE - 4.0);
    if view.store.guest {
        sheet.text(pos2(SIDE + 2.0, 6.0), said);
        return rows.sheet(sheet);
    }
    let name = set.line(does, Theme::text(Face::Text, TEXT_META, theme.foreground), right - SIDE);
    let after = if mark.is_some() { 13.0 + GAP } else { 0.0 };
    let tall = if phone::is_on(set.ctx) { phone::BUTTON } else { 26.0 };
    let size = vec2((name.size().x + after + 20.0).max(136.0), tall);
    let beside = SIDE + 2.0 + said.size().x + 8.0 + size.x <= right;
    let at = if beside { pos2(right - size.x, 2.0) } else { pos2(SIDE + 2.0, 2.0 + said.size().y + 8.0) };
    let place = Rect::from_min_size(at, size);
    sheet.press(place, does, Look::Outline, order);
    let left = place.center().x - (after + name.size().x) / 2.0;
    if let Some(mark) = mark {
        sheet.mark(Align2::LEFT_CENTER, pos2(left, place.center().y), set.icon(mark, 13.0, theme.foreground));
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(left + after, place.center().y), name);
    let over = if beside { place.center().y - said.size().y / 2.0 } else { 2.0 };
    sheet.text(pos2(SIDE + 2.0, over), said);
    rows.pressed(does, sheet);
}
