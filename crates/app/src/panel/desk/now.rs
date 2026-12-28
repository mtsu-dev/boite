//! What a mochi is at: the step of its turn with the calls before it, what it waits for, why it failed or that it
//! sleeps. Then how often it woke by itself today, and what that cost.

use super::{GAP, LABEL, SIDE, label};
use crate::{
    app::{Order, View},
    asks,
    mochis::{
        Here,
        step::{FAILED, NEEDS_ACCOUNT, QUEUED, WAITS},
    },
    order::{Row, State},
    panel::{Wish, page::Rows},
    sheet::{Look, Sheet, meta},
    store::{Conversation, Message},
    texts::{ASLEEP, PAUSED, Text, WORKS},
    theme::{Face, Ground, TEXT_BODY, TEXT_META, Theme, icon},
    tool,
};
use api::{
    Time,
    messages::{Part, Role, Tool, ToolStatus},
    mochis::{Standing, State as Stands, Today},
    questions::told,
    steps::Deed,
};
use egui::{Align2, Color32, Rect, pos2, vec2};

const NOW: Text = Text("Now", "Maintenant");
const ANSWER: Text =
    Text("Answer in the conversation and it carries on.", "Répondez dans la conversation et il reprend.");
const TODAY: Text = Text("Today", "Aujourd'hui");
const NOT_YET: Text = Text("It has not woken on its own today.", "Il ne s'est pas réveillé de lui-même aujourd'hui.");
/// What the list of its steps is opened by.
const STEPS: &str = "steps of its turn";
/// How many of its last steps show.
const LAST: usize = 4;
/// How tall one is, and the disc its mark is on.
const STEP: f32 = 24.0;
const DISC: f32 = 15.0;

/// How it stands, when it has something in hand.
enum Hand {
    Works { step: String, since: Option<Time> },
    Queued,
    Waits(String),
    Failed(String),
    Sleeps,
}

fn hand(view: &View, here: &Here) -> Option<Hand> {
    let words = view.set.words;
    let own = &here.profile.own;
    let row = Row::one(view.store, view.store.thread(here.thread)?);
    if own.status == Standing::Archived {
        return None;
    }
    let problem = here.status.and_then(|status| status.problem.as_deref()).filter(|problem| !problem.is_empty());
    let failed = here.status.is_some_and(|status| status.state == Stands::Error) || problem.is_some();
    Some(match row.state {
        State::Queued => Hand::Queued,
        State::Works => {
            let step = here.step(view).unwrap_or_else(|| words.say(WORKS).into());
            Hand::Works { step, since: row.since }
        }
        State::Awaits(_) => Hand::Works { step: words.state(row.state).unwrap_or_default().into(), since: row.since },
        State::Waits => {
            let asked = view.store.request(here.thread).map(|asked| match asked.question() {
                Some(asked) => told::head(&asked.text),
                None => asks::about(words, asked),
            });
            Hand::Waits(asked.unwrap_or_else(|| words.say(WAITS).into()))
        }
        state if failed || matches!(state, State::Failed | State::Stopped) => {
            let accounts = &view.store.accounts;
            let is_gone = !accounts.is_empty() && accounts.iter().all(|one| one.id != own.selection.account_id);
            let why = || problem.map_or_else(|| words.say(FAILED).into(), |problem| words.kept(problem));
            Hand::Failed(if is_gone { words.say(NEEDS_ACCOUNT).into() } else { why() })
        }
        _ if own.status == Standing::Paused => Hand::Sleeps,
        _ => return None,
    })
}

/// What was said in the turn that runs.
fn turn<'a>(view: &View<'a>, here: &Here) -> impl Iterator<Item = &'a Message> + use<'a> {
    let open: Option<&'a Conversation> = view.store.open.as_ref().filter(|open| open.thread == here.thread);
    let running = open.and_then(Conversation::running).map(|turn| turn.id);
    let all = open.map_or(&[][..], |open| &open.messages[..]).iter().rev();
    // What the person wrote since stands after it.
    all.skip_while(move |message| Some(message.head.turn_id) != running)
        .take_while(move |message| Some(message.head.turn_id) == running)
}

/// The number of the last change of what its turn did, words apart.
pub fn changed(view: &View, here: &Here) -> u64 {
    turn(view, here).map(|message| message.done).max().unwrap_or_default()
}

/// Says whether there is something to say of it.
pub fn now(rows: &mut Rows, view: &View, here: &Here, top: f32) -> bool {
    let Some(hand) = hand(view, here) else { return false };
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (wide, right) = (rows.wide - 2.0 * SIDE, rows.wide - SIDE);
    let (line, ink, mark, hint) = match &hand {
        Hand::Works { step, .. } => (&**step, theme.foreground, None, None),
        Hand::Queued => (words.say(QUEUED), theme.foreground, None, Some(ANSWER)),
        Hand::Waits(asked) => (&**asked, theme.live, None, Some(ANSWER)),
        Hand::Failed(why) => (&**why, theme.danger, Some(icon::WARNING), None),
        Hand::Sleeps => (words.say(PAUSED), theme.foreground, None, Some(ASLEEP)),
    };
    let mut sheet = Sheet::default();
    let middle = top + LABEL / 2.0;
    let of_label = match hand {
        Hand::Works { .. } => theme.foreground,
        Hand::Failed(_) => theme.danger,
        _ => theme.subtle,
    };
    if let Hand::Works { since, .. } = hand {
        sheet.spin(pos2(SIDE + 5.5, middle));
        let name = set.line(words.say(NOW), Theme::text(Face::Title, TEXT_META, of_label), wide);
        sheet.text(pos2(SIDE + 11.0 + GAP, middle - name.size().y / 2.0), name);
        since.into_iter().for_each(|since| sheet.clock(set, Align2::RIGHT_CENTER, pos2(right, middle), since, false));
    } else {
        label(&mut sheet, set, (mark, words.say(NOW)), top, of_label);
    }
    let mut format = Theme::text(Face::Title, TEXT_BODY, ink);
    format.line_height = Some(TEXT_BODY * 1.35);
    let said = set.text(line, format, wide);
    let mut end = top + LABEL + GAP;
    let tall = said.size().y;
    sheet.text(pos2(SIDE, end), said);
    end += tall;
    if let Some(hint) = hint {
        let hint = set.text(words.say(hint), Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
        let tall = hint.size().y;
        sheet.text(pos2(SIDE, end + GAP), hint);
        end += GAP + tall;
    }
    if matches!(hand, Hand::Works { .. }) {
        sheet.sweep(Rect::from_min_size(pos2(SIDE, end + GAP + 4.0), vec2(wide, 3.0)));
        end += GAP + 7.0;
    }
    sheet.size.y = end;
    rows.named(words.say(NOW), sheet);
    let calls: Vec<&Tool> = if matches!(hand, Hand::Works { .. }) { calls(view, here) } else { Vec::new() };
    if !calls.is_empty() {
        steps(rows, view, &calls);
    }
    true
}

/// The calls of the turn that runs, the first one first.
fn calls<'a>(view: &View<'a>, here: &Here) -> Vec<&'a Tool> {
    let said = turn(view, here).filter(|message| message.head.role == Role::Assistant);
    let mut calls: Vec<_> = said
        .flat_map(|message| message.parts.iter().rev())
        .filter_map(|part| if let Part::Tool(call) = part { Some(call) } else { None })
        .collect();
    calls.reverse();
    calls
}

/// How many calls its turn made, and the last of them once a person opens that.
fn steps(rows: &mut Rows, view: &View, calls: &[&Tool]) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let count = match calls.len() {
        1 => words.say(Text("1 step so far", "1 étape pour l'instant")).to_string(),
        count => words.fill(Text("{} steps so far", "{} étapes pour l'instant"), count),
    };
    let (open, right) = (rows.is_flipped(STEPS), rows.wide - SIDE);
    let mut sheet = Sheet::default();
    let place = Rect::from_min_max(pos2(SIDE - 6.0, GAP + 5.0), pos2(right + 6.0, GAP + 31.0));
    sheet.press(place, &*count, Look::Bare, Order::Panel(Wish::Flip(STEPS.into())));
    sheet.fill(Rect::from_min_size(pos2(SIDE, GAP), vec2(right - SIDE, 1.0)), 0, theme.border, Color32::TRANSPARENT);
    let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    let middle = place.center().y;
    sheet.mark(Align2::LEFT_CENTER, pos2(SIDE, middle), set.icon(chevron, 12.0, theme.muted));
    sheet.mark(Align2::LEFT_CENTER, pos2(SIDE + 12.0 + GAP, middle), meta(set, count, theme.muted));
    sheet.size.y = place.bottom();
    rows.pressed(STEPS, sheet);
    if !open {
        return;
    }
    let mut list = Sheet::default();
    let (across, text) = (SIDE + 15.0 + DISC / 2.0, SIDE + 15.0 + DISC + 10.0);
    let said: Vec<_> = calls[calls.len().saturating_sub(LAST)..].iter().map(|call| (call, line(view, call))).collect();
    let said: Vec<_> = said
        .into_iter()
        .map(|(call, (said, face, size))| {
            let ink = if tool::runs(call) { theme.foreground } else { theme.muted };
            (*call, set.text(said, Theme::text(face, size, ink), right - text))
        })
        .collect();
    let tall = |said: &egui::Galley| said.size().y.max(STEP);
    let end = 2.0 + said.iter().map(|(_, said)| tall(said) + 1.0).sum::<f32>() - 1.0;
    // The line behind their marks, from the first to the last.
    list.fill(
        Rect::from_min_max(pos2(across - 0.5, 10.0), pos2(across + 0.5, end - 10.0)),
        0,
        theme.border,
        Color32::TRANSPARENT,
    );
    let mut top = 2.0;
    for (call, said) in said {
        let tall = tall(&said);
        let middle = pos2(across, top + tall / 2.0);
        let ground = theme.seen(set.ctx, Ground::Page, middle);
        list.fill(Rect::from_center_size(middle, vec2(DISC, DISC)), (DISC / 2.0) as u8 + 1, ground, ground);
        match call.status {
            ToolStatus::Running => list.spin(middle),
            ToolStatus::Error => list.mark(Align2::CENTER_CENTER, middle, set.icon(icon::WARNING, 12.0, theme.danger)),
            ToolStatus::Done | ToolStatus::Denied => {
                list.mark(Align2::CENTER_CENTER, middle, set.icon(icon::CHECK, 12.0, theme.success));
            }
        }
        list.text(pos2(text, middle.y - said.size().y / 2.0), said);
        top += tall + 1.0;
    }
    list.size.y = end;
    rows.sheet(list);
}

/// What a call says on its line: a command as it was written, a tool nobody knows by its name, any other in a sentence.
fn line(view: &View, call: &Tool) -> (String, Face, f32) {
    let sentence = || (tool::says(view.set.words, call, !tool::runs(call)), Face::Text, TEXT_META);
    match (tool::deed(call), tool::command(call)) {
        (Deed::Command, Some(command)) => (command.trim().into(), Face::Mono, TEXT_META),
        (Deed::Other, _) => (tool::title(call), Face::Text, TEXT_META),
        _ => sentence(),
    }
}

/// How often it woke by itself, and what that cost. Says whether there is something to say of it.
pub fn day(rows: &mut Rows, view: &View, here: &Here, budget: Option<f64>, top: f32) -> bool {
    let (set, words) = (view.set, view.set.words);
    let Some(status) = here.status.filter(|_| here.profile.own.status != Standing::Archived) else { return false };
    let Today { wakes, quiet, cost_usd, .. } = status.today;
    let times = |count| match count {
        1 => words.either("once".to_string(), "une fois".to_string()),
        _ => words.either(format!("{count} times"), format!("{count} fois")),
    };
    let woke = words.fill(Text("Woke on its own {} today", "S'est réveillé de lui-même {} aujourd'hui"), times(wakes));
    let nothing = words.fill(Text(", {} with nothing to report", ", {} sans rien à signaler"), times(quiet));
    let woke = match (wakes, quiet) {
        (0, _) => words.say(NOT_YET).to_string(),
        (_, 0) => woke + ".",
        _ => woke + &nothing + ".",
    };
    let dollars = |dollars: f64| {
        let dollars = format!("{dollars:.2}");
        words.either(format!("${dollars}"), format!("{}\u{a0}$", dollars.replace('.', ",")))
    };
    let mut cost = String::new();
    // With a budget, how far from it the day is counts from the first wake on.
    if cost_usd > 0.0 || budget.is_some() {
        cost = words.fill(Text(" Spent {} today.", " {} dépensés aujourd'hui."), dollars(cost_usd));
        let past =
            Text(" Past {}, its own wakes wait until tomorrow.", " Au-delà de {}, ses réveils attendent demain.");
        cost.extend(budget.map(|budget| words.fill(past, dollars(budget))));
    }
    let mut sheet = Sheet::default();
    label(&mut sheet, set, (Some(icon::SUN), words.say(TODAY)), top, set.theme.subtle);
    let mut format = Theme::text(Face::Text, TEXT_META, set.theme.muted);
    format.line_height = Some(TEXT_META * 1.45);
    sheet.text(pos2(SIDE, top + LABEL + GAP), set.text(woke + &cost, format, rows.wide - 2.0 * SIDE));
    rows.named(words.say(TODAY), sheet);
    true
}
