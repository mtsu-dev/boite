//! The foot of a message: which model answered, how long it took and what it used.

use super::{
    Kind, NEAR, Scene, Stack,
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
    texts::{COPY, EFFORT, FORK_HERE, FORK_WORKTREE, Text},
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
/// Between two things of the foot.
pub const DOT: &str = "  ·  ";
const TOKENS: [Text; 2] = [Text("{} token", "{} jeton"), Text("{} tokens", "{} jetons")];
/// The room of a sign and the words of a turn on the line of its wave, and what a tool takes on each side of its middle.
const SAID: f32 = 360.0;
const HALF: f32 = 14.0;
/// How high the line of a turn is with nothing but words on it.
const LINE: f32 = 20.0;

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
pub(super) fn end(scene: &Scene, message: &Message, stack: &mut Stack) {
    let foot = under(scene, message);
    let told = message.parts.iter().any(|part| matches!(part, Part::Error { .. }));
    let failed = |turn: &&Turn| turn.status == TurnStatus::Error && !told;
    if let Some(turn) = foot.as_ref().and_then(|foot| foot.turn).filter(failed) {
        stack.put(Kind::Card, &wrong(scene, message, turn.error.as_deref().unwrap_or_default()));
    }
    if scene.wave && scene.shapes.is_last(message.head.id, scene.open) && foot.is_some() {
        stack.put(Kind::Answer, &tiles(scene, message.head.turn_id));
    }
    if let Some(foot) = foot.filter(|_| !scene.wave) {
        foot.put(stack);
    }
}

/// What goes with the wave of a turn that is over: at the end of its line, whose middle is there, what can be done with the
/// answer, and before that or on a line under it what there is to know. All of it shows under a pointer over the answer
/// too, which stands this high over it.
pub fn tools(scene: &Scene, message: &Message, over: f32, (middle, below): (f32, Option<f32>)) -> Sheet {
    let mut sheet = Sheet::default();
    let Some(foot) = under(scene, message) else { return sheet };
    let (set, width) = (scene.set, scene.width);
    let [mut tools, mut facts, mut all] = <[Sheet; 3]>::default();
    let wide = foot.tools(Pos2::ZERO, &mut tools) - super::step(set) + HALF;
    all.place(&tools, vec2(width - wide, middle));
    let right = if below.is_some() { width } else { width - wide - HALF * 2.0 };
    let line = below.unwrap_or(middle);
    if let Some(pass) = foot.under.pass.as_ref().filter(|_| is_news(foot.under)) {
        let end = memory(scene, &mut facts, Pos2::ZERO, pass);
        sheet.place(&facts, vec2(right - end, line));
    } else {
        foot.facts(Pos2::ZERO, right - SAID, &mut facts);
        all.place(&facts, vec2(right - facts.size.x, line));
    }
    sheet.tools(set, Rect::from_min_max(pos2(0.0, -over), pos2(width, line + HALF)), all);
    sheet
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

    /// Puts it under what is said, and under it the files that a person wants to see. One that says nothing at rest has
    /// its line too: it shows there under the pointer, and nothing moves for it.
    pub(super) fn put(&self, stack: &mut Stack) {
        let (scene, over) = (self.scene, stack.column().next(Kind::Foot));
        // The count of the files is a button, taller than the words it stands among, and so are the tools for a finger.
        let counts = self.turn.is_some_and(|turn| edits::of(scene, turn.id).last.is_some());
        let is_tall = counts && self.under.steps == Some(false) || phone::is_on(scene.set.ctx);
        let tall = if is_tall { HALF * 2.0 } else { LINE };
        let mut sheet = self.line(tall / 2.0, over);
        sheet.size = vec2(scene.width, tall);
        if let Some(turn) = self.turn.filter(|turn| scene.shapes.is_closed(turn.id)) {
            let files = edits::files(scene, turn.id, &edits::of(scene, turn.id).files, scene.width);
            sheet.place(&files, vec2(0.0, tall));
        }
        stack.put(Kind::Foot, &sheet);
    }

    /// How long a turn worked and what can be done with its answer, on a line with its middle there, under what it ends,
    /// which stands this high over it. An old one that did it with no step, and well, says it under the pointer.
    fn line(&self, middle: f32, over: f32) -> Sheet {
        let Scene { shapes, width, .. } = *self.scene;
        let at = pos2(0.0, middle);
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
        line.tools(self.scene.set, Rect::from_min_max(pos2(0.0, -over), pos2(width, middle + NEAR)), more);
        line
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
        // A phone has no room for it beside the one that begins again: the menu of the conversation forks its last one.
        let fork = fork.filter(|_| !(is_last && phone::is_on(set.ctx)));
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
