//! The foot of a message: which model answered, how long it took and what it used.

use super::{
    GAP, IN, Scene,
    folded::Under,
    opener::{does, is_cut, is_news, memory, opener},
    placed::told,
    spent, wrong,
};
use crate::{
    app::Order,
    edits, phone,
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
    messages::{Part, Role},
    providers::Model,
    turns::{Execution, Turn, TurnStatus, Usage},
};
use egui::{Align2, Pos2, Rect, Vec2, pos2, vec2};

const AGAIN: Text = Text("Retry this answer", "Relancer cette réponse");
const FORK: Text = Text("Fork from here", "Bifurquer depuis ici");
const FORK_WORKTREE: Text = Text("Fork into a new worktree", "Bifurquer dans un nouveau worktree");
/// Between two things of the foot.
pub(super) const DOT: &str = "  ·  ";
const TOKENS: [Text; 2] = [Text("{} token", "{} jeton"), Text("{} tokens", "{} jetons")];
const AFTER_ANSWER: f32 = 20.0;
const AFTER_LAST: f32 = 34.0;
/// What a count of files adds over the line, and under it.
const COUNT: f32 = 3.5;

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
    let times = [spent::worked(scene, turn), spent::alone(scene, turn), spent::waited(scene, turn)];
    let used = turn.usage.iter().flat_map(|usage| words.used(usage));
    let cost = turn.usage.as_ref().and_then(|usage| usage.cost_usd_equivalent).map(|cost| words.cost(cost));
    let lines = [Some(runs), level].into_iter().chain(times).flatten().chain(used).chain(cost);
    lines.collect::<Vec<_>>().join("\n")
}

/// What the last message of a turn ends with: why it failed, how long it worked and what can be done with it.
pub(super) fn end(scene: &Scene, message: &Message, sheet: &mut Sheet) {
    let Some(foot) = under(scene, message) else {
        sheet.size.y += if sheet.size.y > 0.0 { GAP } else { 0.0 };
        return;
    };
    let told = message.parts.iter().any(|part| matches!(part, Part::Error { .. }));
    if let Some(turn) = foot.turn.filter(|turn| turn.status == TurnStatus::Error && !told) {
        let why = wrong(scene, message, turn.error.as_deref().unwrap_or_default());
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&why, vec2(IN, top));
    }
    if scene.wave && foot.ends() {
        let tiles = tiles(scene, message.head.turn_id);
        let gap = if sheet.size.y > 0.0 && tiles.size.y > 0.0 { 22.0 } else { 0.0 };
        sheet.place(&tiles, vec2(0.0, sheet.size.y + gap));
    }
    foot.put(sheet);
}

/// The line under a message, when it is the last of a turn that is over.
pub(super) fn under<'a>(scene: &'a Scene<'a>, message: &'a Message) -> Option<Foot<'a>> {
    let turn = scene.open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let under = scene.shapes.under(message.head.turn_id).filter(|under| under.at == Some(message.head.id))?;
    let goes = message.streams() || turn.is_some_and(|turn| turn.finished_at.is_none());
    (!goes).then_some(Foot { scene, message, turn, under })
}

/// The line under an answer, and what it is about.
pub(super) struct Foot<'a> {
    scene: &'a Scene<'a>,
    message: &'a Message,
    turn: Option<&'a Turn>,
    under: &'a Under,
}

impl Foot<'_> {
    /// Whether it opens the steps of its turn.
    pub(super) const fn opens(&self) -> bool {
        self.under.steps.is_some()
    }

    /// Whether the conversation ends there.
    fn ends(&self) -> bool {
        self.scene.shapes.is_last(self.message.head.id, self.scene.open)
    }

    /// Puts it under what is said, and under it the files that a person wants to see.
    pub(super) fn put(&self, sheet: &mut Sheet) {
        // One that says something at rest says so on a line of its own.
        let (middle, after) = match (self.ends(), self.stays()) {
            (true, _) => (22.0, AFTER_LAST),
            (false, true) => (22.0, AFTER_LAST + AFTER_ANSWER),
            (false, false) => (AFTER_ANSWER / 2.0, AFTER_ANSWER),
        };
        // The count of the files is a button, taller than the words it stands among.
        let counts = self.turn.is_some_and(|turn| edits::of(self.scene, turn.id).last.is_some());
        let taller = if counts && self.under.steps == Some(false) { COUNT } else { 0.0 };
        let (middle, after) = (middle + taller, after + 2.0 * taller);
        let (scene, bottom) = (self.scene, sheet.size.y);
        self.draw(pos2(IN, bottom + middle), sheet);
        sheet.size = vec2(scene.width, bottom + after);
        if let Some(turn) = self.turn.filter(|turn| scene.shapes.is_closed(turn.id)) {
            let files = edits::files(scene, turn.id, &edits::of(scene, turn.id).files, scene.width);
            sheet.place(&files, vec2(0.0, bottom + middle + 14.0));
            sheet.size.y = bottom + after + files.size.y;
        }
    }

    /// Whether it says something at rest. On a phone it always does: its tools show.
    fn stays(&self) -> bool {
        let is_cut = self.turn.is_some_and(|turn| is_cut(turn.status));
        is_cut || self.opens() || is_news(self.under) || phone::is_on(self.scene.set.ctx)
    }

    /// How long a turn worked and what can be done with its answer. An old one that did it with no step, and well, says
    /// it under the pointer.
    fn draw(&self, at: Pos2, sheet: &mut Sheet) {
        let Scene { shapes, width, .. } = *self.scene;
        let (mut line, mut more) = (Sheet::default(), Sheet::default());
        let (mut left, mut end) = (at.x, width);
        // One that nobody knows the time of names what a press on it does.
        let opens = || self.under.steps.map(|is_open| does(self.scene.set.words, is_open).into());
        let name = |turn| spent::worked(self.scene, turn).or_else(opens);
        let turn = self.turn.and_then(|turn| Some((turn, turn.finished_at?, name(turn)?)));
        if let Some((turn, to, name)) = turn {
            let rests = self.under.steps.is_some() || is_cut(turn.status) || shapes.rests(turn.id);
            left = self.worked(turn, (&name, to), at, if rests { &mut line } else { &mut more });
            if let Some(is_open) = self.under.steps {
                left = opener(self.scene, &mut line, turn.id, (at, left), &name, is_open);
                let edits = edits::of(self.scene, turn.id);
                if edits.last.is_some() && !is_open {
                    left = edits::counted(self.scene, &mut line, turn.id, &edits.files, (left + 8.0, at.y));
                    end = edits::whole(self.scene, &mut line, turn.id, &edits.files, (width, at.y));
                }
            }
        }
        if let Some(pass) = self.under.pass.as_ref().filter(|_| is_news(self.under)) {
            left = memory(self.scene, &mut line, pos2(left + 12.0, at.y), pass);
        }
        left = self.tools(pos2(left + 31.0, at.y), &mut more);
        self.facts(pos2(left - 8.0, at.y), end, &mut more);
        sheet.place(&line, Vec2::ZERO);
        super::beside(self.scene.set, sheet, vec2(width, at.y + 14.0), more);
    }

    /// How long it worked, and when it was cut if it was. Says where that ends.
    fn worked(&self, turn: &Turn, (worked, to): (&str, Time), at: Pos2, sheet: &mut Sheet) -> f32 {
        let set = self.scene.set;
        let mut left = at.x;
        if turn.status == TurnStatus::Stopped {
            sheet.mark(Align2::LEFT_CENTER, at, set.icon(icon::SQUARE, 12.0, set.theme.muted));
            left += 18.0;
        }
        let mut said = worked.to_string();
        if self.under.steps.is_none() {
            said.extend(spent::waited(self.scene, turn).map(|waited| format!("{DOT}{waited}")));
        }
        if is_cut(turn.status) {
            said.extend([DOT, &set.words.ended(turn.status, to)]);
        }
        let said = meta(set, said, set.theme.muted);
        let right = left + said.size().x;
        // As a button, it is read by its name.
        if self.opens() {
            sheet.mark(Align2::LEFT_CENTER, pos2(left, at.y), said);
        } else {
            sheet.note(pos2(left, at.y - said.size().y / 2.0), said);
        }
        right
    }

    /// The buttons. Says where they end.
    fn tools(&self, at: Pos2, sheet: &mut Sheet) -> f32 {
        let Scene { set, open, .. } = *self.scene;
        let (words, message) = (set.words, self.message);
        let answer = answer(self.scene, message);
        let does = |mark, name: &str, act| Some((mark, name.to_string(), act));
        let copy = does(icon::COPY, words.say(COPY), Act::Does(Order::Copy(answer.clone())));
        let turn = message.head.turn_id;
        let is_last = open.turns.last().is_some_and(|last| last.id == turn);
        let again = does(icon::AGAIN, words.say(AGAIN), Act::Does(Order::Again(turn)));
        // While its steps are closed, the last message of a turn may be out of sight, and a fork must not lose it.
        let whole =
            open.messages.iter().rfind(|other| other.head.turn_id == turn).filter(|_| self.under.steps.is_some());
        let message_id = whole.unwrap_or(message).head.id;
        let fork = |worktree| {
            let point = PointParams { thread_id: message.head.thread_id, message_id };
            Order::fork::<Fork>(ForkParams { point, worktree })
        };
        let ways =
            [(icon::FORK, words.say(FORK_HERE), fork(false)), (icon::BRANCH, words.say(FORK_WORKTREE), fork(true))];
        let fork = does(icon::FORK, words.say(FORK), Act::Offers(ways.into()));
        let tells = self.turn.and_then(|turn| does(icon::INFO, &details(self.scene, turn), Act::Tells));
        let copy = copy.filter(|_| !answer.is_empty());
        let mut left = at.x;
        // A phone has no room for it here: the menu of the conversation forks it.
        let fork = fork.filter(|_| !phone::is_on(set.ctx));
        for (mark, name, act) in [copy, again.filter(|_| is_last), fork, tells].into_iter().flatten() {
            sheet.tool(set, pos2(left, at.y), mark, name, act);
            left += super::step(set);
        }
        left
    }

    /// What there is to know besides, as long as there is room for it: when it ended, what its mochi remembers of it, what
    /// was summarized and what it used.
    fn facts(&self, at: Pos2, end: f32, sheet: &mut Sheet) {
        let Scene { set, .. } = *self.scene;
        let (mut left, mut is_first) = (at.x, true);
        let mut fact = |said: String, sheet: &mut Sheet| {
            let said = meta(set, if is_first { said } else { format!("{DOT}{said}") }, set.theme.muted);
            let place = Rect::from_min_size(pos2(left, at.y - 10.0), vec2(said.size().x, 20.0));
            if place.right() > end {
                return None;
            }
            (left, is_first) = (place.right(), false);
            sheet.mark(Align2::LEFT_CENTER, place.left_center(), said);
            Some(place)
        };
        let ended = self.turn.and_then(|turn| Some((turn, turn.finished_at?))).filter(|(turn, _)| !is_cut(turn.status));
        if let Some((turn, to)) = ended {
            spent::share(self.scene, turn).and_then(|share| fact(share, sheet));
            if self.under.steps.is_some() {
                spent::waited(self.scene, turn).and_then(|waited| fact(waited, sheet));
            }
            fact(set.words.ended(turn.status, to), sheet);
        }
        for made in &self.under.summaries {
            fact(made.said(set.words), sheet);
        }
        let used = self.turn.and_then(|turn| turn.usage.as_ref());
        if let Some((usage, said)) = used.and_then(|usage| Some((usage, tokens(set.words, usage)?)))
            && let Some(place) = fact(said, sheet)
        {
            sheet.told(place, set.words.used(usage).join("\n"), true);
        }
        if let Some(pass) = self.under.pass.as_ref().filter(|_| !is_news(self.under)) {
            let from = pos2(left + if is_first { 0.0 } else { 14.0 }, at.y);
            let mut said = Sheet::default();
            if memory(self.scene, &mut said, from, pass) <= end {
                sheet.place(&said, Vec2::ZERO);
            }
        }
    }
}

/// All that a turn used, in one count.
fn tokens(words: &Words, usage: &Usage) -> Option<String> {
    let all = usage.input_tokens + usage.output_tokens + usage.cache_read_tokens + usage.cache_write_tokens;
    (all > 0).then(|| words.fill(TOKENS[usize::from(all > 1)], words.short(all)))
}

/// What the agent answered in all of the turn of a message, as it is read: what a copy of it takes.
fn answer(scene: &Scene, message: &Message) -> String {
    let its = |other: &(usize, &Message)| {
        other.1.head.turn_id == message.head.turn_id && other.1.head.role == Role::Assistant
    };
    let said = scene.open.messages.iter().enumerate().filter(its).flat_map(|(item, message)| {
        let parts = message.parts.iter().enumerate();
        parts.filter_map(move |(index, part)| match part {
            Part::Text(text) if scene.shapes.draws(scene.open, item, index) => {
                Some(told(scene.shapes, message, &text.text))
            }
            _ => None,
        })
    });
    said.map(|said| said.trim().to_string()).filter(|said| !said.is_empty()).collect::<Vec<_>>().join("\n\n")
}
