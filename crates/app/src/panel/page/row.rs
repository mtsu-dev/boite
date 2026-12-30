//! How a row is drawn, and what a person does with one that stands for a file: tell it to the agent, by its menu or by
//! bringing it to the box.

use super::{END, INSET, Mark, Row, STEP};
use crate::{
    app::Order,
    diff, menu,
    order::State,
    phone,
    sheet::{Look, Setter, Sheet, Sign, meta, whole},
    texts::{OPEN, Text},
    theme::{Face, Ground, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, CursorIcon, DragAndDrop, Id, LayerId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

const TO_MESSAGE: Text = Text("Add to message", "Ajouter au message");

/// The file or the folder that is on its way to the box, by its path.
struct Carried(String);

/// What a count of lines takes at the end of a banner.
const COUNT: f32 = 46.0;

/// From one of the tools of a row to the next.
pub fn step(set: &Setter) -> f32 {
    if phone::is_on(set.ctx) { phone::BUTTON } else { 30.0 }
}

/// The room of so many tools at the end of a row. Under a pointer they are over what stands there, on a phone beside it.
pub fn kept(set: &Setter, tools: usize) -> f32 {
    if phone::is_on(set.ctx) && tools > 0 { tools as f32 * step(set) + 4.0 } else { 0.0 }
}

/// What of the room of a row takes a press.
fn ground(room: Rect) -> Rect {
    room.shrink2(vec2(6.0, 1.0))
}

impl Row {
    pub(super) fn lay(&self, set: &Setter, size: Vec2) -> Sheet {
        let (theme, mut sheet) = (set.theme, Sheet::default());
        if let Some(own) = &self.own {
            if let Some(order) = &self.order {
                sheet.press(own.press, self.title.clone(), Look::Bare, order.clone());
                sheet.known(whole());
            }
            sheet.place(&own.sheet, Vec2::ZERO);
            if !self.tools.is_empty() {
                sheet.tools(set, own.press, self.tools(set, own.tools));
            }
            return sheet;
        }
        let ground = ground(Rect::from_min_size(Pos2::ZERO, size));
        let folds = if self.heads.is_some() { STEP } else { 0.0 };
        let (left, right) = (INSET + folds + self.depth as f32 * STEP, size.x - END - kept(set, self.tools.len()));
        // Its first line stands a little higher when it has two.
        let middle = if self.under.is_empty() { size.y / 2.0 } else { 18.0 };
        if self.banner {
            let whole = Rect::from_min_size(Pos2::ZERO, size);
            sheet.fill(whole, 0, theme.surface_3, Color32::TRANSPARENT);
            sheet.fill(whole.with_min_y(whole.bottom() - 1.0), 0, theme.border, Color32::TRANSPARENT);
        }
        if let Some(order) = &self.order {
            sheet.press(ground, self.title.clone(), Look::Bare, order.clone());
            sheet.known(whole());
        }
        if let Some(open) = self.heads.or(self.folder) {
            let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
            sheet.mark(
                Align2::CENTER_CENTER,
                pos2(left - if self.banner { 37.0 } else { 30.0 }, middle),
                set.icon(chevron, 13.0, theme.muted),
            );
        }
        let at = pos2(left - 14.0, middle);
        match &self.mark {
            Some(Mark::Icon(mark, ink)) => sheet.mark(Align2::CENTER_CENTER, at, set.icon(*mark, 14.0, *ink)),
            Some(Mark::Sign(sign)) => sheet.sign(at, sign.clone()),
            Some(Mark::Letter(letter, ink)) => {
                let ground = Rect::from_center_size(at, vec2(18.0, 18.0));
                sheet.fill(ground, RADIUS_SM, ink.gamma_multiply(0.18), Color32::TRANSPARENT);
                let letter = set.line(letter.to_string(), Theme::text(Face::Mono, TEXT_META, *ink), 18.0);
                sheet.mark(Align2::CENTER_CENTER, at, letter);
            }
            Some(Mark::Tick(mark, ink, name, order)) => {
                let place = Rect::from_center_size(at, vec2(26.0, 26.0));
                sheet.press(place, name.clone(), Look::Bare, order.clone());
                // Each press turns it over.
                sheet.known(Id::unique("a tick"));
                sheet.mark(Align2::CENTER_CENTER, at, set.icon(*mark, 14.0, *ink));
            }
            None => {}
        }
        let mut end = right;
        if self.banner {
            // Each count has its column, so that those of all the files stand under each other.
            for tally in [(0, self.tally.1), (self.tally.0, 0)] {
                sheet.mark(Align2::RIGHT_CENTER, pos2(end, middle), diff::tally(set, tally));
                end -= COUNT;
            }
        } else if self.tally != (0, 0) {
            let tally = diff::tally(set, self.tally);
            end -= tally.size().x + 10.0;
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), tally);
        } else if let Some(since) = self.since {
            let turns = self.state.is_some_and(State::is_busy);
            sheet.clock(set, Align2::RIGHT_CENTER, pos2(right - if turns { 19.0 } else { 0.0 }, middle), since, turns);
            end -= 100.0;
        } else if !self.end.is_empty() {
            let said = meta(set, &*self.end, self.ink.unwrap_or(theme.muted));
            end -= said.size().x + 10.0;
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), said);
        }
        let says = |state: &State| self.since.is_none() && !matches!(state, State::New | State::Rests);
        if let Some(state) = self.state.filter(says) {
            sheet.sign(pos2(end, middle), Sign::State(state));
            end -= 16.0;
        }
        let (face, ink) = match (self.under.is_empty(), self.quiet) {
            (true, false) if self.folder.is_some() => (Face::Medium, theme.foreground),
            (true, false) => (Face::Text, theme.foreground),
            (false, false) => (Face::Title, theme.foreground),
            (_, true) => (Face::Text, theme.muted),
        };
        let mut format = Theme::text(face, TEXT_BODY, ink);
        if self.struck {
            format.strikethrough = Stroke::new(1.0, ink);
        }
        let title = set.line(&*self.title, format, end - left);
        let mut from = left;
        // The folders give way first: the name of the file stays whole.
        if !self.lead.is_empty() {
            let room = end - left - title.size().x;
            let lead = set.line(
                &*self.lead,
                Theme::text(Face::Text, TEXT_BODY, if self.banner { theme.muted } else { theme.suggestion }),
                room.max(0.0),
            );
            from += lead.size().x;
            sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), lead);
        }
        let after = from + title.size().x + 8.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(from, middle), title);
        if !self.after.is_empty() && after < end - 20.0 {
            let said = set.line(&*self.after, Theme::text(Face::Text, TEXT_META, theme.muted), end - after);
            sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), said);
        }
        if !self.under.is_empty() {
            let under = set.line(&*self.under, Theme::text(Face::Text, TEXT_META, theme.muted), right - left);
            sheet.mark(Align2::LEFT_CENTER, pos2(left, 37.0), under);
        }
        if !self.tools.is_empty() {
            sheet.tools(set, ground, self.tools(set, pos2(size.x - END, middle)));
        }
        sheet
    }

    /// What it says beside its title, for a screen reader.
    pub(super) fn about(&self) -> String {
        let said = [&self.lead, &self.under, &self.after, &self.end].map(|said| said.as_str());
        said.into_iter().filter(|said| !said.is_empty()).collect::<Vec<_>>().join(", ")
    }

    fn kind(&self) -> char {
        if self.folder.is_some() { icon::FOLDER } else { icon::FILE }
    }

    /// What its second button opens. A button of it opens the same for the keyboard.
    pub(super) fn menu(&self, ui: &Ui, set: &Setter, id: Id, room: Rect, orders: &mut Vec<Order>) {
        if self.menu.is_empty() {
            return;
        }
        let row = ui.interact(ground(room), id.with("menu"), Sense::click() - Sense::FOCUSABLE);
        menu::beside(ui, &row, |ui| {
            let chosen = self.menu.iter().filter(|(mark, name, _)| menu::item(ui, set, *mark, name));
            orders.extend(chosen.map(|(.., order)| order.clone()));
        });
    }

    /// Its tools, over what it says at its end.
    fn tools(&self, set: &Setter, right: Pos2) -> Sheet {
        let mut tools = Sheet::default();
        let wide = self.tools.len() as f32 * step(set);
        let ground = Rect::from_center_size(pos2(right.x - wide / 2.0 + 4.0, right.y), vec2(wide + 6.0, 28.0));
        if !phone::is_on(set.ctx) {
            let over = set.theme.seen(set.ctx, Ground::Page, right).blend(set.theme.hover);
            tools.fill(ground, 6, over, Color32::TRANSPARENT);
        }
        for (nth, (mark, name, act)) in self.tools.iter().enumerate() {
            let center = pos2(right.x - 11.0 - (self.tools.len() - 1 - nth) as f32 * step(set), right.y);
            tools.tool(set, center, *mark, name.clone(), act.clone());
        }
        tools
    }
}

/// What a person does with the file of a row, whose button has this name.
pub(super) fn held(ui: &Ui, set: &Setter, id: Id, room: Rect, row: &Row, orders: &mut Vec<Order>) {
    let (words, theme) = (set.words, set.theme);
    let held = ui.interact(ground(room), id, Sense::click_and_drag());
    menu::beside(ui, &held, |ui| {
        if menu::item(ui, set, row.kind(), words.say(OPEN)) {
            orders.extend(row.order.clone());
        }
        menu::rule(ui, set);
        if menu::item(ui, set, icon::AT, words.say(TO_MESSAGE)) {
            orders.push(Order::Mention(row.path.clone()));
        }
    });
    if held.drag_started() {
        held.dnd_set_drag_payload(Carried(row.path.clone()));
    }
    let carried = held.dragged() && DragAndDrop::has_payload_of_type::<Carried>(ui.ctx());
    if let Some(at) = ui.input(|input| input.pointer.latest_pos()).filter(|_| carried) {
        ui.set_cursor_icon(CursorIcon::Grabbing);
        let painter = ui.ctx().layer_painter(LayerId::new(egui::Order::Tooltip, id));
        let name = set.line(&*row.title, Theme::text(Face::Text, TEXT_META, theme.foreground), 240.0);
        let mark = set.icon(row.kind(), 13.0, theme.muted);
        let place = Rect::from_min_size(at + vec2(12.0, 8.0), vec2(name.size().x + 42.0, 28.0));
        painter.rect(
            place,
            RADIUS_MD,
            theme.surface_2,
            Theme::hairline(theme.surface_2.blend(theme.edge)),
            StrokeKind::Inside,
        );
        painter.galley(pos2(place.left() + 9.0, place.center().y - mark.size().y / 2.0), mark, theme.muted);
        painter.galley(pos2(place.left() + 30.0, place.center().y - name.size().y / 2.0), name, theme.foreground);
    }
}

/// Takes in the box what a person lets go there. Says whether something is held over it.
pub fn dropped(ui: &Ui, place: Rect, orders: &mut Vec<Order>) -> bool {
    let carried = DragAndDrop::payload::<Carried>(ui.ctx()).filter(|_| ui.rect_contains_pointer(place));
    if let Some(Carried(path)) = carried.as_deref()
        && ui.input(|input| input.pointer.any_released())
    {
        orders.push(Order::Mention(path.clone()));
    }
    carried.is_some()
}
