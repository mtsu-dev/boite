//! What a mochi is: what it runs on, where and since when, what wakes it, and the first notes of its memory.

mod wakes;

use super::{
    Asks, Pane,
    desk::{APART, GAP, LABEL, SIDE, label, offers},
    page::{Page, Rows},
};
use crate::{
    app::{Order, View},
    choices,
    mochis::{Here, What, runs},
    sheet::{Act, Look, Sheet, Sign, meta},
    texts::{EDIT, MEMORY, MEMORY_FAILED, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    times::local,
};
use api::mochis::{Brain, GetBrain, PassStatus, Who};
use chrono::{Datelike, Local};
use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

const SINCE: Text = Text("Since {}", "Depuis le {}");
const EMPTY: Text = Text("Nothing noted yet.", "Rien de noté pour l'instant.");
const WRITE: Text = Text("Write a note", "Écrire une note");
const NOTE: Text = Text("1 note", "1 note");
const MANY: Text = Text("{} notes", "{} notes");
/// How many notes show.
const NOTES: usize = 3;
/// How tall a line of its small texts is.
const LINE: f32 = 19.0;

#[derive(Default)]
pub struct Card {
    page: Page,
    revision: u64,
    brain: Option<Brain>,
    problem: Option<String>,
}

impl Pane for Card {
    fn ask(&mut self, asks: &Asks) {
        let Some(here) = Here::of(asks.store, asks.thread) else {
            return;
        };
        let who = Who { agent_id: Some(here.profile.id), thread_id: None };
        asks.ask::<Self, GetBrain>(who, |pane, brain, _| {
            match brain {
                Ok(brain) => (pane.brain, pane.problem) = (Some(brain), None),
                Err(problem) => pane.problem = Some(problem),
            }
            pane.revision += 1;
        });
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(here) = view.mochi() else { return };
        let brain = self.brain.as_ref().ok_or(self.problem.as_ref());
        self.page.show(ui, view, self.revision, orders, |rows| {
            identity(rows, view, &here);
            wakes::routines(rows, view, &here);
            wakes::triggers(rows, view, &here);
            memory(rows, view, &here, brain);
        });
    }
}

/// What heads a part, with what it says and the one thing that is done from there at the end of its line.
fn heads(rows: &mut Rows, named: (char, &str), top: f32, said: &str, does: Option<(char, &str, Order)>) {
    let (set, mut sheet) = (rows.set, Sheet::default());
    let (ink, middle, mut right) = (set.theme.subtle, top + LABEL / 2.0, rows.wide - SIDE);
    label(&mut sheet, set, (Some(named.0), named.1), top, ink);
    if let Some((mark, name, order)) = does {
        sheet.tool(set, pos2(right - 5.0, middle), mark, name, Act::Does(order));
        right -= 22.0;
    }
    if !said.is_empty() {
        sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), meta(set, said, ink));
    }
    sheet.size.y = top + LABEL + 4.0;
    rows.named(named.1, sheet);
}

/// A few words in the place of what there is not, or over what is there.
fn says(rows: &mut Rows, text: &str, ink: Color32) {
    let mut sheet = Sheet::default();
    let said = rows.set.text(text, Theme::text(Face::Text, TEXT_META, ink), rows.wide - 2.0 * SIDE);
    sheet.text(pos2(SIDE, 2.0), said);
    sheet.size.y += 4.0;
    rows.sheet(sheet);
}

/// Its model, its machine and its age, each in a small frame, on as many lines as they need.
fn identity(rows: &mut Rows, view: &View, here: &Here) {
    let (set, words, theme, own) = (view.set, view.set.words, view.set.theme, &here.profile.own);
    let agent = view.store.agent(&own.selection.provider_id);
    let model = choices::model(view.store, &runs::choice(&own.selection)).map_or(agent, |model| &model.name);
    let settings = Order::Mochi(Some(What::Settings(here.profile.id)));
    let (born, now) = (local(here.profile.created_at).year(), Local::now().year());
    let year = if born == now { String::new() } else { format!(" {born}") };
    let since = words.fill(SINCE, words.short_day(here.profile.created_at, false) + &year);
    let logo = Sign::Agent(own.selection.provider_id.clone(), agent.into());
    let all = [
        (Err(logo), model, Some(settings)),
        (Ok(icon::MONITOR), view.machines.name(view.seat), None),
        (Ok(icon::CALENDAR), &*since, None),
    ];
    let (right, mut sheet) = (rows.wide - SIDE, Sheet::default());
    let (mut left, mut top, mut bottom) = (SIDE, 18.0, 18.0);
    let mut format = Theme::text(Face::Medium, TEXT_META, theme.muted);
    format.line_height = Some(18.0);
    for (mark, name, order) in all {
        let said = set.text(name, format.clone(), right - SIDE - 35.0);
        let size = vec2(said.size().x + 35.0, said.size().y + 6.0);
        if left > SIDE && left + size.x > right {
            (left, top) = (SIDE, bottom + GAP);
        }
        let place = Rect::from_min_size(pos2(left, top), size);
        sheet.fill(place, RADIUS_MD, theme.surface_2, theme.border);
        let at = pos2(left + 14.5, place.center().y);
        // A press on its model leads to where it is chosen.
        if let Some(order) = order {
            sheet.press(place, name, Look::Bare, order);
        } else {
            sheet.told(place, name, false);
        }
        match mark {
            Ok(mark) => sheet.mark(Align2::CENTER_CENTER, at, set.icon(mark, 13.0, theme.muted)),
            Err(logo) => sheet.sign(at, logo),
        }
        sheet.name(Align2::LEFT_TOP, pos2(left + 27.0, top + 3.0), said);
        (left, bottom) = (place.right() + GAP, bottom.max(place.bottom()));
    }
    sheet.size.y = bottom;
    rows.pressed("what it is", sheet);
}

fn memory(rows: &mut Rows, view: &View, here: &Here, brain: Result<&Brain, Option<&String>>) {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    let notes: Vec<_> = brain.iter().flat_map(|brain| notes(&brain.memory)).collect();
    let count = match notes.len() {
        0 => String::new(),
        1 => words.say(NOTE).into(),
        many => words.fill(MANY, many),
    };
    let opens = Order::Mochi(Some(What::Brain(here.profile.id)));
    let edits = (!notes.is_empty() && !view.store.guest).then(|| (icon::PENCIL, words.say(EDIT), opens.clone()));
    heads(rows, (icon::BRAIN, words.say(MEMORY)), APART, &count, edits);
    if let Err(problem) = brain {
        return rows.missing(problem);
    }
    let pass = here.status.and_then(|status| status.memory.as_ref());
    if let Some(pass) = pass.filter(|pass| pass.status == PassStatus::Error) {
        says(rows, &words.kept(pass.summary.as_deref().unwrap_or(words.say(MEMORY_FAILED))), theme.danger);
    }
    if notes.is_empty() {
        return offers(rows, view, words.say(EMPTY), (Some(icon::PENCIL), words.say(WRITE)), opens);
    }
    let mut format = Theme::text(Face::Text, TEXT_META, theme.muted);
    format.line_height = Some(LINE);
    let (wide, mut sheet) = (rows.wide - 2.0 * SIDE, Sheet::default());
    for note in notes.iter().take(NOTES) {
        let said = set.text(*note, format.clone(), wide);
        let top = sheet.size.y + 5.0;
        sheet.text(pos2(SIDE, top), said);
        sheet.size.y += 5.0;
    }
    sheet.size.y += 24.0;
    rows.sheet(sheet);
}

/// The lines of a memory that say something, without their marks.
fn notes(memory: &str) -> impl Iterator<Item = &str> {
    let lines = memory.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.map(|line| line.trim_start_matches(['-', '*', ' ']))
}
