//! The foot of a message: which model answered, how long it took and what it used.

use super::{GAP, IN, Scene, wrong};
use crate::{
    app::Order,
    markdown::cut,
    sheet::{Act, Sheet, Sign, meta},
    store::{Message, Store},
    texts::{COPY, EFFORT, FORK_HERE, Text},
    theme::icon,
    tiles::tiles,
    words::Words,
};
use api::{
    Time,
    branches::{Fork, ForkParams, PointParams},
    messages::Part,
    providers::Model,
    turns::{Execution, Turn, TurnStatus},
};
use egui::{Align2, Pos2, Rect, Vec2, pos2, vec2};

const AGAIN: Text = Text("Retry this answer", "Relancer cette réponse");
const FORK: Text = Text("Fork from here", "Bifurquer depuis ici");
const FORK_WORKTREE: Text = Text("Fork into a new worktree", "Bifurquer dans un nouveau worktree");
const WAITED: Text = Text("waited {} for you", "vous a attendu {}");
/// Between two things of the foot.
const DOT: &str = "  ·  ";
const TOKENS: [Text; 2] = [Text("{} token", "{} jeton"), Text("{} tokens", "{} jetons")];
const AFTER_ANSWER: f32 = 20.0;
const AFTER_LAST: f32 = 34.0;

/// Who answers: a mochi by its face, or the model by the mark of its agent.
pub(super) fn name(scene: &Scene, message: &Message) -> Sheet {
    let Scene { set, store, open, .. } = *scene;
    let mut sheet = Sheet::default();
    let (name, sign) = if let Some(mochi) = store.mochis.iter().find(|mochi| mochi.thread == Some(open.thread)) {
        (mochi.name.clone(), Sign::Mochi(mochi.portrait.clone()))
    } else {
        let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id).map(|turn| &turn.execution);
        let provider = turn.map(|turn| &*turn.provider_id);
        let Some(provider) = provider.or_else(|| Some(&*store.thread(open.thread)?.provider_id)) else {
            return sheet;
        };
        let agent = store.agent(provider);
        let models = store.provider(provider).map_or(&[][..], |provider| &provider.models);
        let model = model(store, provider, turn).filter(|_| models.len() > 1);
        (model.map_or(agent, |model| &model.name).to_string(), Sign::Agent(provider.into(), agent.into()))
    };
    sheet.sign(pos2(11.0, 10.0), sign);
    sheet.mark(Align2::LEFT_CENTER, pos2(24.0, 10.0), meta(set, name, set.theme.muted));
    sheet
}

/// The model a turn ran on, or the one its agent takes when none was asked for.
pub(super) fn model<'a>(store: &'a Store, provider: &str, turn: Option<&Execution>) -> Option<&'a Model> {
    let asked = turn.and_then(|turn| turn.effective_model.as_ref().or(turn.model.as_ref()));
    store.provider(provider)?.models.iter().find(|model| asked.map_or(model.default, |id| *id == model.id))
}

/// For how many seconds it worked, without those it stood on the person.
fn own(turn: &Turn, from: Time, to: Time) -> f32 {
    (to.0 - from.0).saturating_sub_unsigned(turn.waited.unwrap_or_default()) as f32 / 1000.0
}

/// How long it stood on them, once it is worth a word.
fn waited(words: &Words, turn: &Turn) -> Option<String> {
    let seconds = turn.waited.filter(|waited| *waited >= 1000)? as f32 / 1000.0;
    Some(words.fill(WAITED, words.lasted(seconds)))
}

/// All there is to know of a turn, a line each: what it ran on, how hard it thought, what it used and what that costs.
fn details(scene: &Scene, turn: &Turn) -> String {
    let (words, on) = (scene.set.words, &turn.execution);
    let model = model(scene.store, &on.provider_id, Some(on));
    let name = model.map_or_else(|| on.model.clone(), |model| Some(model.name.clone()));
    let agent = scene.store.agent(&on.provider_id);
    let runs = name.filter(|name| name != agent).map_or_else(|| agent.into(), |name| format!("{agent}, {name}"));
    let level = on.effort.as_ref().map(|effort| {
        let known = model.and_then(|model| model.effort.as_ref()?.levels.iter().find(|level| level.id == *effort));
        words.set_to(words.say(EFFORT), known.map_or(&**effort, |level| words.level(level)))
    });
    let times = turn.started_at.zip(turn.finished_at);
    let worked = times.map(|(from, to)| words.worked(turn.status, own(turn, from, to)));
    let waited = waited(words, turn);
    let used = turn.usage.iter().flat_map(|usage| words.used(usage));
    let cost = turn.usage.as_ref().and_then(|usage| usage.cost_usd_equivalent).map(|cost| words.cost(cost));
    let lines = [Some(runs), level, worked, waited].into_iter().flatten().chain(used).chain(cost);
    lines.collect::<Vec<_>>().join("\n")
}

/// What the last message of a turn ends with: why it failed, how long it worked and what can be done with it.
pub(super) fn end(scene: &Scene, message: &Message, sheet: &mut Sheet) {
    let Scene { open, width, wave, .. } = *scene;
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let last = open.messages.iter().rfind(|other| other.head.turn_id == message.head.turn_id);
    let last = last.is_some_and(|last| last.head.id == message.head.id);
    if !last || message.streams() || turn.is_some_and(|turn| turn.finished_at.is_none()) {
        sheet.size.y += if sheet.size.y > 0.0 { GAP } else { 0.0 };
        return;
    }
    let told = message.parts.iter().any(|part| matches!(part, Part::Error { .. }));
    if let Some(turn) = turn.filter(|turn| turn.status == TurnStatus::Error && !told) {
        let why = wrong(scene, message, turn.error.as_deref().unwrap_or_default());
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&why, vec2(IN, top));
    }
    let ends = open.messages.last().is_some_and(|last| last.head.id == message.head.id);
    if ends && wave {
        let tiles = tiles(scene, message.head.turn_id);
        let gap = if sheet.size.y > 0.0 && tiles.size.y > 0.0 { 22.0 } else { 0.0 };
        sheet.place(&tiles, vec2(0.0, sheet.size.y + gap));
    }
    // One that was cut short says so on a line of its own.
    let cut = turn.is_some_and(|turn| matches!(turn.status, TurnStatus::Error | TurnStatus::Stopped));
    let (middle, after) = match (ends, cut) {
        (true, _) => (22.0, AFTER_LAST),
        (false, true) => (22.0, AFTER_LAST + AFTER_ANSWER),
        (false, false) => (AFTER_ANSWER / 2.0, AFTER_ANSWER),
    };
    let bottom = sheet.size.y;
    foot(scene, message, turn, pos2(IN, bottom + middle), ends, sheet);
    sheet.size = vec2(width, bottom + after);
}

/// What a turn used, all in one, and each count under the pointer. Says how wide it is.
fn used(scene: &Scene, turn: Option<&Turn>, at: Pos2, sheet: &mut Sheet) -> f32 {
    let Scene { set, .. } = *scene;
    let Some(usage) = turn.and_then(|turn| turn.usage.as_ref()) else { return 0.0 };
    let all = usage.input_tokens + usage.output_tokens + usage.cache_read_tokens + usage.cache_write_tokens;
    if all == 0 {
        return 0.0;
    }
    let said = set.words.fill(TOKENS[usize::from(all > 1)], set.words.short(all));
    let said = meta(set, format!("{DOT}{said}"), set.theme.muted);
    let size = said.size();
    sheet.told(
        Rect::from_min_size(pos2(at.x, at.y - 10.0), vec2(size.x, 20.0)),
        set.words.used(usage).join("\n"),
        true,
    );
    sheet.mark(Align2::LEFT_CENTER, at, said);
    size.x
}

/// How long a turn worked and what can be done with its answer. An old one that went well says it under the pointer.
fn foot(scene: &Scene, message: &Message, turn: Option<&Turn>, at: Pos2, ends: bool, sheet: &mut Sheet) {
    let Scene { set, .. } = *scene;
    let (mut line, mut more) = (Sheet::default(), Sheet::default());
    let mut left = at.x;
    let times = turn.and_then(|turn| Some((turn, turn.started_at?, turn.finished_at?)));
    if let Some((turn, from, to)) = times {
        let status = turn.status;
        let cut = matches!(status, TurnStatus::Error | TurnStatus::Stopped);
        if status == TurnStatus::Stopped {
            line.mark(Align2::LEFT_CENTER, at, set.icon(icon::SQUARE, 12.0, set.theme.muted));
            left += 18.0;
        }
        let from_left = left;
        let worked = set.words.worked(status, own(turn, from, to));
        let worked = match waited(set.words, turn) {
            Some(waited) => format!("{worked}{DOT}{waited}"),
            None => worked,
        };
        let worked = meta(set, worked, set.theme.muted);
        let ended = meta(set, format!("{DOT}{}", set.words.ended(status, to)), set.theme.muted);
        let middle = left + worked.size().x;
        left = middle + ended.size().x;
        let top = at.y - worked.size().y / 2.0;
        (if cut || ends { &mut line } else { &mut more }).text(pos2(from_left, top), worked);
        (if cut { &mut line } else { &mut more }).mark(Align2::LEFT_CENTER, pos2(middle, at.y), ended);
        left += used(scene, Some(turn), pos2(left, at.y), &mut more) + 31.0;
    }
    let words = message.parts.iter().filter_map(|part| match part {
        Part::Text(text) if !text.text.trim().is_empty() => Some(cut(&text.text).0),
        _ => None,
    });
    let words = words.collect::<Vec<_>>().join("\n\n");
    let said = !words.is_empty();
    let does = |mark, name: &str, act| Some((mark, name.to_string(), act));
    let copy = does(icon::COPY, set.words.say(COPY), Act::Does(Order::Copy(words))).filter(|_| said);
    let again = does(icon::AGAIN, set.words.say(AGAIN), Act::Does(Order::Again(message.head.turn_id))).filter(|_| ends);
    let fork = |worktree| {
        let point = PointParams { thread_id: message.head.thread_id, message_id: message.head.id };
        Order::fork::<Fork>(ForkParams { point, worktree })
    };
    let ways =
        [(icon::FORK, set.words.say(FORK_HERE), fork(false)), (icon::BRANCH, set.words.say(FORK_WORKTREE), fork(true))];
    let fork = does(icon::FORK, set.words.say(FORK), Act::Offers(ways.into()));
    let tells = turn.and_then(|turn| does(icon::INFO, &details(scene, turn), Act::Tells));
    for (mark, name, act) in [copy, again, fork, tells].into_iter().flatten() {
        more.tool(set, pos2(left, at.y), mark, name, act);
        left += 32.0;
    }
    sheet.place(&line, Vec2::ZERO);
    sheet.aside(Rect::from_min_size(Pos2::ZERO, vec2(scene.width, at.y + 14.0)), more);
}
