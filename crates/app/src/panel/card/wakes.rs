//! What wakes a mochi: the routines it runs by itself, then what it listens to outside.

use super::{GAP, LINE, SIDE, heads, offers, says};
use crate::{
    app::{Order, View},
    form,
    mochis::{
        Here, What,
        sheet::{routines, triggers},
    },
    panel::page::Rows,
    phone,
    sheet::{Act, Look, Setter, Sheet, meta},
    texts::{ASLEEP, COPY, EDIT, EDIT_ONE, PAUSED, REMOVE, REMOVE_ONE, ROUTINES, TOGGLE},
    theme::{Face, Ground, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::{
    mochis::Standing,
    routines::{Outcome, Remove, Routine, RoutineParams},
    triggers::Trigger,
};
use egui::{Align2, Color32, Rect, Shape, TextFormat, Vec2, pos2, vec2};

/// What is over the first line of one of them, and under its last.
const OVER: f32 = 7.0;
/// The same of a routine.
const AROUND: f32 = 13.0;
/// From one of its small buttons to the next.
const STEP: f32 = 26.0;
/// Where the words of a trigger begin, after its sign.
const AFTER: f32 = SIDE + 31.0;
const SWITCH: Vec2 = vec2(36.0, 22.0);

/// Whether the person can change what wakes it.
fn may(view: &View, here: &Here) -> bool {
    !view.store.guest && here.profile.own.status != Standing::Archived
}

/// Its routines, the next to run first.
pub fn routines(rows: &mut Rows, view: &View, here: &Here) {
    let (words, id) = (view.set.words, here.profile.id);
    let mut own: Vec<_> = here.known.routines.iter().filter(|one| one.agent_id == id).collect();
    own.sort_by_key(|one| (one.next_at.map_or(i64::MAX, |at| at.0), std::cmp::Reverse(one.updated_at)));
    let mut top = 26.0;
    if here.profile.own.status == Standing::Paused {
        rows.gap(top);
        says(rows, words.say(ASLEEP), view.set.theme.muted);
        top = GAP;
    }
    let adds = Order::Mochi(Some(What::Routine(id, None)));
    let name = words.say(routines::ADD);
    let may = may(view, here);
    let more = (!own.is_empty() && may).then(|| (icon::PLUS, name, adds.clone()));
    heads(rows, (icon::CALENDAR, words.say(ROUTINES)), top, "", more);
    if own.is_empty() && !may {
        rows.gap(AROUND);
        return says(rows, words.say(routines::NONE), view.set.theme.muted);
    }
    if own.is_empty() {
        return offers(rows, view, words.say(routines::NONE), (Some(icon::PLUS), name), adds);
    }
    own.into_iter().enumerate().for_each(|(nth, routine)| planned(rows, view, here, routine, nth == 0));
}

fn title(ink: Color32) -> TextFormat {
    let mut format = Theme::text(Face::Medium, TEXT_META, ink);
    format.line_height = Some(LINE);
    format
}

/// One of them: its name, when it runs next, and what came of it last. Its buttons take the place of the time under the
/// pointer.
fn planned(rows: &mut Rows, view: &View, here: &Here, routine: &Routine, is_first: bool) {
    let (set, words, theme, right) = (view.set, view.set.words, view.set.theme, rows.wide - SIDE);
    let runs = here.is_up() && routine.enabled;
    // None of them runs while its mochi sleeps.
    let next = if here.is_up() { routines::stands(words, routine) } else { words.say(PAUSED).into() };
    let next = if runs && routine.next_at.is_some() { words.fill(routines::NEXT, next) } else { next };
    let next = meta(set, next, if runs { theme.subtle } else { theme.muted });
    let (room, middle) = (next.size(), AROUND + LINE / 2.0);
    let mut sheet = Sheet::default();
    if !is_first {
        sheet.fill(
            Rect::from_min_size(pos2(SIDE, 0.0), vec2(right - SIDE, 1.0)),
            0,
            theme.border,
            Color32::TRANSPARENT,
        );
    }
    let looks = if routine.check.is_some() { 12.0 + GAP } else { 0.0 };
    let name = set.text(routines::title(words, routine), title(theme.foreground), right - room.x - 10.0 - looks - SIDE);
    let place = Rect::from_min_size(pos2(SIDE, AROUND), name.size());
    sheet.told(place, routines::title(words, routine), false);
    sheet.told(place, &*routine.prompt, true);
    sheet.name(Align2::LEFT_TOP, place.min, name);
    if let Some(check) = &routine.check {
        let at = pos2(place.right() + GAP + 6.0, middle);
        sheet.mark(Align2::CENTER_CENTER, at, set.icon(icon::RADAR, 12.0, theme.subtle));
        sheet.told(Rect::from_center_size(at, Vec2::splat(14.0)), words.fill(routines::CHECKED, check), true);
    }
    let time = Rect::from_min_size(pos2(right - room.x, middle - room.y / 2.0), room);
    sheet.told(time, routines::describe(words, &routine.schedule), true);
    sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), next);
    let mut bottom = place.bottom();
    if let Some(last) = routines::last(words, routine) {
        let ink = if routine.last_outcome == Some(Outcome::Error) { theme.danger } else { theme.muted };
        let last = set.text(last, Theme::text(Face::Text, TEXT_META, ink), right - SIDE);
        let tall = last.size().y;
        sheet.text(pos2(SIDE, bottom + 2.0), last);
        bottom += 2.0 + tall;
    }
    sheet.size = vec2(rows.wide, bottom + AROUND);
    if may(view, here) {
        let whole = Rect::from_min_size(pos2(0.0, 0.0), sheet.size);
        let acts = acts(view, here, routine);
        if phone::is_on(set.ctx) {
            // A finger has them under it, one beside the other.
            for (nth, (mark, name, act)) in acts.into_iter().enumerate() {
                let at = pos2(SIDE + 14.0 + phone::BUTTON * nth as f32, bottom + 18.0);
                sheet.tool(set, at, mark, name, act);
            }
            sheet.size.y = bottom + 36.0;
        } else {
            sheet.aside(whole, tools(set, acts, (right, middle, room.x)));
        }
    }
    rows.named(&routine.name, sheet);
}

/// What can be done with it.
fn acts(view: &View, here: &Here, routine: &Routine) -> Vec<(char, &'static str, Act)> {
    let words = view.set.words;
    let mut all: Vec<_> = routines::acts(words, here.known, routine)
        .into_iter()
        .filter_map(|(mark, name, order)| Some((mark, name, Act::Does(order?))))
        .collect();
    let edit = Order::Mochi(Some(What::Routine(here.profile.id, Some(routine.id))));
    let remove = Order::tell::<Remove>(RoutineParams { routine_id: routine.id, thread_id: None });
    all.push((icon::PENCIL, words.say(EDIT), Act::Does(edit)));
    // It asks once more, as a menu does.
    all.push((icon::TRASH, words.say(REMOVE), Act::Offers(vec![(icon::TRASH, words.say(REMOVE), remove)])));
    all
}

/// The same over its time.
fn tools(set: &Setter, all: Vec<(char, &'static str, Act)>, (right, middle, room): (f32, f32, f32)) -> Sheet {
    let mut sheet = Sheet::default();
    let wide = room.max(STEP * all.len() as f32);
    let place = Rect::from_min_max(pos2(right - wide, middle - 12.0), pos2(right + 4.0, middle + 12.0));
    sheet.fill(place, 4, set.theme.seen(set.ctx, Ground::Page, place.center()), Color32::TRANSPARENT);
    for (nth, (mark, name, act)) in all.into_iter().rev().enumerate() {
        sheet.tool(set, pos2(right - 10.0 - STEP * nth as f32, middle), mark, name, act);
    }
    sheet
}

/// What it listens to outside, each with whether it does now.
pub fn triggers(rows: &mut Rows, view: &View, here: &Here) {
    let (words, id) = (view.set.words, here.profile.id);
    let own: Vec<_> = here.known.triggers.iter().filter(|trigger| trigger.own.agent_id == id).collect();
    let may = may(view, here);
    let adds = || (icon::PLUS, words.say(triggers::ADD), Order::Mochi(Some(What::Trigger(id, None))));
    heads(rows, (icon::ZAP, words.say(triggers::TITLE)), GAP, "", may.then(adds));
    if own.is_empty() {
        rows.gap(AROUND);
        says(rows, words.say(triggers::NONE), view.set.theme.muted);
    }
    own.into_iter().for_each(|trigger| heard(rows, view, here, trigger, may));
}

fn heard(rows: &mut Rows, view: &View, here: &Here, trigger: &Trigger, may: bool) {
    let (set, words, theme, right) = (view.set, view.set.words, view.set.theme, rows.wide - SIDE);
    let (own, mut sheet) = (&trigger.own, Sheet::default());
    let mut lines = vec![(triggers::about(view, here, trigger), theme.subtle)];
    lines.extend(triggers::faults(view, here, trigger).into_iter().map(|why| (words.say(why).into(), theme.danger)));
    let last = triggers::last(words, trigger);
    lines.extend(last.map(|(said, failed)| (said, if failed { theme.danger } else { theme.muted })));
    let wide = right - SWITCH.x - 10.0 - AFTER;
    let name = set.text(&*own.name, title(theme.foreground), wide);
    let mut bottom = OVER + name.size().y;
    sheet.told(Rect::from_min_size(pos2(AFTER, OVER), name.size()), &*own.name, false);
    sheet.name(Align2::LEFT_TOP, pos2(AFTER, OVER), name);
    for (said, ink) in lines {
        let said = set.text(said, Theme::text(Face::Text, TEXT_META, ink), wide);
        let tall = said.size().y;
        sheet.text(pos2(AFTER, bottom + 1.0), said);
        bottom += 1.0 + tall;
    }
    let middle = OVER + (bottom - OVER) / 2.0;
    let sign = set.icon(triggers::sign(trigger), 14.0, theme.muted);
    sheet.mark(Align2::CENTER_CENTER, pos2(SIDE + 12.0, middle), sign);
    if may {
        let place = Rect::from_center_size(pos2(right - SWITCH.x / 2.0, middle), SWITCH);
        sheet.press(place, words.fill(TOGGLE, &own.name), Look::Bare, triggers::flips(trigger));
        turned(&mut sheet, set, place, own.enabled);
    }
    if let Some(path) = &trigger.webhook_path {
        bottom = reached(&mut sheet, set, &triggers::address(view.store, path), (bottom + 5.0, right));
    }
    if may {
        let mut left = SIDE + 14.0;
        let edit = Order::Mochi(Some(What::Trigger(here.profile.id, Some(trigger.id))));
        let tests = own.enabled.then(|| (icon::PLAY, triggers::TEST_IT, Act::Does(triggers::tests(trigger))));
        let removes = Act::Offers(vec![(icon::TRASH, words.say(REMOVE), triggers::removes(trigger))]);
        let all = [(icon::PENCIL, EDIT_ONE, Act::Does(edit)), (icon::TRASH, REMOVE_ONE, removes)];
        for (mark, name, act) in tests.into_iter().chain(all) {
            sheet.tool(set, pos2(left, bottom + 18.0), mark, words.fill(name, &own.name), act);
            left += STEP + 3.0;
        }
        bottom += 31.0;
    }
    let under = Rect::from_min_size(pos2(SIDE, bottom + OVER), vec2(right - SIDE, 1.0));
    sheet.fill(under, 0, theme.border, Color32::TRANSPARENT);
    sheet.size = vec2(rows.wide, under.bottom());
    rows.named(&own.name, sheet);
}

/// A switch that a press on its place turns.
fn turned(sheet: &mut Sheet, set: &Setter, place: Rect, on: bool) {
    form::tracked(set.theme, place, if on { 1.0 } else { 0.0 }).into_iter().for_each(|shape: Shape| sheet.shape(shape));
}

/// Where the outside calls it, to be taken from there. Says where that ends.
fn reached(sheet: &mut Sheet, set: &Setter, address: &str, (top, right): (f32, f32)) -> f32 {
    let theme = set.theme;
    let place = Rect::from_min_max(pos2(SIDE, top), pos2(right - 32.0, top + 26.0));
    sheet.fill(place, RADIUS_MD, theme.surface_2, theme.border);
    let said = set.line(address, Theme::text(Face::Text, TEXT_META, theme.foreground), place.width() - 16.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(place.left() + 8.0, place.center().y), said);
    sheet.told(place, address, true);
    let copies = Act::Does(Order::Copy(address.into()));
    sheet.tool(set, pos2(right - 12.0, place.center().y), icon::COPY, set.words.say(COPY), copies);
    place.bottom()
}
