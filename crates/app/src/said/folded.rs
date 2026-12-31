//! How the messages of a conversation show: what folds into one line of it, what a turn leaves out until its steps are
//! opened, and under which of its messages its own line stands.

mod failed;
mod wakes;

use super::{
    asked,
    checked::{Row, Summary, summary},
    compacts,
    hidden::{Read, Reads, read, shows_work},
    placed::{Placing, is_made},
    work,
};
use crate::{
    edits::Edits,
    runs::Fold,
    sheet::Sheet,
    store::{Conversation, Message},
};
use api::{
    MessageId, Time, TurnId,
    messages::{Part, Role},
    mochis::Pass,
    turns::{Operation, Turn, TurnStatus, work_before},
};
use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
};
use wakes::Wake;

/// How a message shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    #[default]
    Whole,
    /// Another line stands for it.
    Gone,
    /// The last of the attempts that failed, from this item on.
    Failed(usize),
    /// The last of the times in a row that its cache was kept warm, which stands for that many.
    Warm(usize),
    /// What the core wrote to have the older messages summarized, when nothing else says what came of that.
    Summed,
    /// The first of a time that the agent woke for nothing, under a line that says so.
    Quiet {
        /// It shows under its line.
        open: bool,
    },
}

/// How a person reads a conversation.
pub struct How<'a> {
    pub reads: Reads,
    pub folds: &'a HashSet<Fold>,
    /// The last look back of its mochi at what was said.
    pub pass: Option<&'a Pass>,
    /// What each turn did stands in its wave, which opens and folds by itself.
    pub wave: bool,
}

/// How the messages of a conversation show.
#[derive(Default)]
pub struct Shapes {
    shapes: Vec<Shape>,
    /// The parts that a message leaves out, for as long as the steps of its turn are closed.
    left: HashMap<MessageId, Vec<usize>>,
    under: HashMap<TurnId, Under>,
    /// The lines that stand for the times the agent woke for nothing, over the item that is the first of one.
    rows: HashMap<usize, Vec<Row>>,
    /// The turns of each series, by any of them.
    series: HashMap<TurnId, Rc<[TurnId]>>,
    /// What is to be opened for the messages of a wake to show.
    closed: HashMap<TurnId, Vec<Fold>>,
    /// The time of the newest message that shows before each one.
    before: Vec<Option<Time>>,
    /// The last item that shows.
    last: Option<usize>,
    /// The last turn that shows: neither a summary nor a call that keeps a cache warm comes after another.
    newest: Option<TurnId>,
    /// The turn that a conversation at rest ends on.
    rests: Option<TurnId>,
    /// The turn at work, when all that it does shows.
    works: Option<TurnId>,
    /// What each turn leaves out, and what that was read from.
    read: HashMap<TurnId, (u64, Rc<Read>)>,
    /// What each turn changed, once it was asked for.
    edits: RefCell<HashMap<TurnId, Rc<Edits>>>,
    /// The files that the turn at work changed, laid out: what follows the last message is laid out at each frame.
    files: OnceCell<Rc<Sheet>>,
    /// Where what each turn made stands, and what that was read from.
    placing: RefCell<HashMap<TurnId, (u64, Rc<Placing>)>>,
    /// For how long what a turn goes on with had been worked on before it, for those that go on with something.
    before_turn: HashMap<TurnId, u64>,
    /// They are those of the conversation of a mochi.
    is_of_mochi: bool,
}

/// What the line of a turn says, and where it stands.
#[derive(Default)]
pub(super) struct Under {
    /// The last of its messages that shows, if it is one that has a line under it.
    pub at: Option<MessageId>,
    /// The first answer that shows, which says who speaks.
    pub named: Option<MessageId>,
    /// All that shows of it yet is something that it made.
    is_page: bool,
    /// Whether its steps are open, when it has some to open.
    pub steps: Option<bool>,
    /// How much was summarized on the way, and after it.
    pub summaries: Vec<Summary>,
    /// Its mochi looked back at it.
    pub pass: Option<Pass>,
}

impl Shapes {
    pub fn of(open: &Conversation, how: &How, was: Self) -> Self {
        let mut items: HashMap<TurnId, Vec<usize>> = HashMap::new();
        for (item, message) in open.messages.iter().enumerate() {
            items.entry(message.head.turn_id).or_default().push(item);
        }
        let shapes = vec![Shape::Whole; open.messages.len()];
        let before_turn = work_before(&open.turns);
        let mut all = Self { shapes, before_turn, is_of_mochi: how.reads.mochi, ..Self::default() };
        // A wave has no line for what was summarized after its turn: that keeps its own.
        if !how.wave {
            all.tidy(open, &items);
        }
        all.summed(open, &items);
        if !how.wave {
            let wakes = all.steps(open, how, &items, &was);
            all.checks(open, how.folds, &wakes);
            all.failures(open);
        }
        all.warm(open);
        all.place(open);
        all.looked_back(open, how.pass);
        all
    }

    pub fn shape(&self, item: usize) -> Shape {
        self.shapes.get(item).copied().unwrap_or_default()
    }

    pub fn shows(&self, item: usize) -> bool {
        self.shape(item) != Shape::Gone
    }

    /// Whether no more than this many show before an item.
    pub fn is_near(&self, item: usize, count: usize) -> bool {
        let before = self.shapes.iter().take(item).rev().filter(|shape| **shape != Shape::Gone);
        before.take(count).count() < count
    }

    /// How many show from an item on.
    pub fn count(&self, from: usize) -> usize {
        self.shapes.iter().skip(from).filter(|shape| **shape != Shape::Gone).count()
    }

    pub fn edits(&self, turn: TurnId, read: impl FnOnce() -> Edits) -> Rc<Edits> {
        self.edits.borrow_mut().entry(turn).or_insert_with(|| Rc::new(read())).clone()
    }

    pub(super) fn files(&self, lay: impl FnOnce() -> Sheet) -> Rc<Sheet> {
        self.files.get_or_init(|| Rc::new(lay())).clone()
    }

    /// Where what a turn made stands. It is read again when something was said.
    pub fn placing(&self, open: &Conversation, turn: TurnId) -> Rc<Placing> {
        let mut from = DefaultHasher::new();
        for message in open.messages.iter().filter(|message| message.head.turn_id == turn) {
            (message.revision, message.streams()).hash(&mut from);
        }
        (open.before.is_some(), open.running().is_some_and(|running| running.id == turn)).hash(&mut from);
        let from = from.finish();
        let known = self.placing.borrow().get(&turn).filter(|(of, _)| *of == from).map(|(_, known)| known.clone());
        known.unwrap_or_else(|| {
            let placing = Rc::new(Placing::of(open, self, turn));
            self.placing.borrow_mut().insert(turn, (from, placing.clone()));
            placing
        })
    }

    pub const fn is_of_mochi(&self) -> bool {
        self.is_of_mochi
    }

    /// The parts that a message leaves out.
    pub fn left(&self, message: MessageId) -> &[usize] {
        self.left.get(&message).map_or(&[], |left| left)
    }

    /// Whether a line stands for a message.
    fn is_folded(&self, item: usize) -> bool {
        matches!(self.shape(item), Shape::Gone | Shape::Quiet { open: false })
    }

    /// Whether a part of a message shows: a line may stand for it, or for the steps of its turn.
    pub fn draws(&self, open: &Conversation, item: usize, part: usize) -> bool {
        !self.is_folded(item) && !self.left(open.messages[item].head.id).contains(&part)
    }

    /// Whether a turn has steps that wait behind its line.
    pub fn is_closed(&self, turn: TurnId) -> bool {
        self.under(turn).is_some_and(|under| under.steps == Some(false))
    }

    /// Whether a turn is at work and shows all that it does.
    pub fn works(&self, turn: TurnId) -> bool {
        self.works == Some(turn)
    }

    /// Whether the line of a turn says what it changed: the last of its steps that changed something does otherwise.
    pub fn tells_changes(&self, turn: TurnId) -> bool {
        self.is_closed(turn) || self.works(turn)
    }

    /// Whether the line of its turn stands under a message.
    pub fn ends(&self, message: &Message) -> bool {
        self.under(message.head.turn_id).is_some_and(|under| under.at == Some(message.head.id))
    }

    pub fn newest(&self) -> Option<TurnId> {
        self.newest
    }

    pub(super) fn under(&self, turn: TurnId) -> Option<&Under> {
        self.under.get(&turn)
    }

    pub(super) fn rows(&self, item: usize) -> &[Row] {
        self.rows.get(&item).map_or(&[], |rows| rows)
    }

    pub(super) fn before(&self, item: usize) -> Option<Time> {
        self.before.get(item).copied().flatten()
    }

    pub(super) fn before_turn(&self, turn: TurnId) -> u64 {
        self.before_turn.get(&turn).copied().unwrap_or_default()
    }

    pub(super) fn is_last(&self, message: MessageId, open: &Conversation) -> bool {
        self.last.is_some_and(|last| open.messages[last].head.id == message)
    }

    pub(super) fn rests(&self, turn: TurnId) -> bool {
        self.rests == Some(turn)
    }

    /// The time that a message shows: a series that is folded has the one of its last.
    pub(super) fn time(&self, open: &Conversation, item: usize) -> Time {
        let folded = self.rows(item).first().filter(|row| !row.is_open);
        folded.map_or(open.messages[item].head.created_at, |row| Time(row.at))
    }

    /// The turns that fold with this one in a series.
    pub fn members(&self, turn: TurnId) -> &[TurnId] {
        self.series.get(&turn).map_or(&[], |members| members)
    }

    /// What is to be opened for a message to show, or for this part of it to.
    pub fn over(&self, open: &Conversation, item: usize, part: Option<usize>) -> Vec<Fold> {
        let head = &open.messages[item].head;
        let is_folded = self.is_folded(item);
        if let Some(folds) = self.closed.get(&head.turn_id).filter(|_| is_folded) {
            return folds.clone();
        }
        let left = self.left(head.id);
        let is_out = !left.is_empty() && (is_folded || part.is_some_and(|part| left.contains(&part)));
        if is_out { vec![Fold::Steps(head.turn_id)] } else { Vec::new() }
    }

    /// Where the line of what nobody read stands for this message: over it, or over the next of its turn that shows.
    pub fn first(&self, open: &Conversation, unread: MessageId) -> Option<MessageId> {
        let item = open.item(unread)?;
        if self.shows(item) {
            return Some(unread);
        }
        let turn = open.messages[item].head.turn_id;
        let mut next = open.messages.iter().enumerate().skip(item + 1);
        let found = next.find(|(item, message)| {
            message.head.turn_id == turn && message.head.role != Role::User && self.shows(*item)
        });
        found.map(|(_, message)| message.head.id)
    }

    /// Another number when a message shows otherwise.
    pub fn key(&self, open: &Conversation, item: usize) -> u64 {
        let Some(message) = open.messages.get(item) else { return 0 };
        let (id, turn) = (message.head.id, message.head.turn_id);
        let mut key = DefaultHasher::new();
        (self.shape(item), self.left(id), self.before(item).map(|at| at.0), self.last == Some(item)).hash(&mut key);
        self.rows(item).hash(&mut key);
        self.placing(open, turn).hash(&mut key);
        work::is_at(self, open, message).hash(&mut key);
        asked::told_below(open, message).hash(&mut key);
        // Only the last turn can be asked again, and the news of another may come after its messages.
        open.turns.last().is_some_and(|last| last.id == turn).hash(&mut key);
        if let Some(under) = self.under(turn) {
            (under.named == Some(id), under.at == Some(id), under.steps, self.rests(turn)).hash(&mut key);
            if under.at == Some(id) {
                let pass = under.pass.as_ref().map(|pass| (pass.at.0, std::mem::discriminant(&pass.status)));
                (&under.summaries, pass, self.before_turn(turn)).hash(&mut key);
            }
        }
        key.finish()
    }

    /// The summaries that the core made by itself, which went well: the line of the turn before each says so.
    fn tidy(&mut self, open: &Conversation, items: &HashMap<TurnId, Vec<usize>>) {
        if !open.turns.iter().any(is_tidying) {
            return;
        }
        let mut turns: Vec<_> = open.turns.iter().filter(|turn| items.contains_key(&turn.id)).collect();
        turns.sort_by_key(|turn| (turn.queued_at.0, turn.id));
        let mut before = None;
        for turn in turns {
            if !is_tidying(turn) {
                before = if turn.execution.operation == Some(Operation::Keepalive) { before } else { Some(turn.id) };
                continue;
            }
            // Nothing shows before it: it stays where it is.
            let Some(before) = before else { continue };
            let its = &items[&turn.id];
            its.iter().for_each(|item| self.shapes[*item] = Shape::Gone);
            let mut told: Vec<_> =
                its.iter().flat_map(|item| &open.messages[*item].parts).filter_map(summary).collect();
            if told.is_empty() {
                told.push(Summary::default());
            }
            self.under.entry(before).or_default().summaries.append(&mut told);
        }
    }

    /// What the core wrote to have the older messages summarized is for the agent: what came of that shows in its place.
    fn summed(&mut self, open: &Conversation, items: &HashMap<TurnId, Vec<usize>>) {
        for turn in open.turns.iter().filter(|turn| compacts::is_one(turn)) {
            let mut its = items.get(&turn.id).into_iter().flatten().copied();
            let asked = its.find(|item| compacts::is_asked(&open.messages[*item]));
            let Some(asked) = asked.filter(|item| self.shows(*item)) else { continue };
            self.shapes[asked] = match turn.status {
                _ if !compacts::is_silent(open, turn) => Shape::Gone,
                TurnStatus::Error => {
                    // The card that says why stands under it.
                    let message = &open.messages[asked];
                    self.left.insert(message.head.id, (0..message.parts.len()).collect());
                    Shape::Whole
                }
                _ => Shape::Summed,
            };
        }
    }

    /// Leaves the steps of each turn out unless they are open, and says which turns had nothing for the person.
    fn steps(
        &mut self,
        open: &Conversation,
        how: &How,
        items: &HashMap<TurnId, Vec<usize>>,
        was: &Self,
    ) -> HashMap<TurnId, Wake> {
        let mut wakes = HashMap::new();
        for turn in &open.turns {
            let is_apart = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive));
            let Some(items) = items.get(&turn.id).filter(|_| !is_apart && turn.status != TurnStatus::Queued) else {
                continue;
            };
            if shows_work(turn, how.reads) {
                self.works = Some(turn.id);
            }
            let read = known(open, turn, items, how.reads, was);
            let kept = self.read.entry(turn.id).insert_entry(read);
            let read = kept.get().1.clone();
            if let Some(reason) = &read.quiet {
                let items = items.iter().enumerate().filter(|(nth, _)| !read.after.contains(nth));
                let items: Vec<_> = items.map(|(_, item)| *item).collect();
                if !items.is_empty() {
                    wakes.insert(turn.id, Wake { turn: turn.id, items, reason: reason.clone() });
                }
            } else if read.opens {
                let is_open = how.folds.contains(&Fold::Steps(turn.id));
                self.under.entry(turn.id).or_default().steps = Some(is_open);
                if !is_open {
                    self.leave(open, turn.id, items, &read.left);
                }
            }
        }
        wakes
    }

    /// Leaves these parts of a turn out.
    fn leave(&mut self, open: &Conversation, turn: TurnId, items: &[usize], left: &[Vec<usize>]) {
        let mut shows = false;
        let mut summaries = Vec::new();
        for (nth, (item, left)) in items.iter().zip(left).enumerate() {
            let message = &open.messages[*item];
            if left.is_empty() {
                shows = true;
                continue;
            }
            summaries.extend(left.iter().filter_map(|part| summary(&message.parts[*part])));
            self.left.insert(message.head.id, left.clone());
            // A turn that says nothing still has its line, which needs a message to stand under.
            if left.len() == message.parts.len() && (shows || nth + 1 < items.len()) {
                self.shapes[*item] = Shape::Gone;
            } else {
                shows = true;
            }
        }
        self.under.entry(turn).or_default().summaries.splice(0..0, summaries);
    }

    /// Finds under which message the line of each turn stands, and what is around each.
    fn place(&mut self, open: &Conversation) {
        // Those have a line of their own, unless they failed.
        let is_apart = |turn: &&Turn| match turn.execution.operation {
            Some(Operation::Keepalive) => true,
            Some(Operation::Compact) => turn.status != TurnStatus::Error,
            _ => false,
        };
        let apart: HashSet<_> = open.turns.iter().filter(is_apart).map(|turn| turn.id).collect();
        let (mut newest, mut lined) = (None, None);
        for (item, message) in open.messages.iter().enumerate() {
            self.before.push(newest);
            if !self.shows(item) {
                continue;
            }
            newest = newest.max(Some(self.time(open, item)));
            self.last = Some(item);
            let (id, turn) = (message.head.id, message.head.turn_id);
            if apart.contains(&turn) || self.closed.contains_key(&turn) {
                continue;
            }
            self.newest = Some(turn);
            let under = self.under.entry(turn).or_default();
            if !is_of_nobody(message) {
                under.at = Some(id);
                lined = Some(turn);
            }
            if message.head.role == Role::Assistant && (under.named.is_none() || under.is_page) {
                (under.named, under.is_page) = (Some(id), is_made(message));
            }
        }
        let goes = |turn: &Turn| matches!(turn.status, TurnStatus::Queued | TurnStatus::Running);
        let is_done = |id: &TurnId| open.turns.iter().any(|turn| turn.id == *id && turn.status == TurnStatus::Done);
        self.rests = lined.filter(|turn| is_done(turn) && !open.turns.iter().any(goes));
    }

    /// Its mochi looked back at the last turn that ended before that with something for the person.
    fn looked_back(&mut self, open: &Conversation, pass: Option<&Pass>) {
        let Some(pass) = pass else { return };
        let followed = |turn: &&Turn| {
            let is_apart = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive));
            let is_quiet =
                turn.quiet == Some(true) || self.read.get(&turn.id).is_some_and(|(_, read)| read.quiet.is_some());
            let is_over = matches!(turn.status, TurnStatus::Done | TurnStatus::Error);
            is_over && !is_apart && !is_quiet && turn.finished_at.is_some_and(|end| end <= pass.at)
        };
        let last = open.turns.iter().filter(followed).max_by_key(|turn| turn.finished_at);
        if let Some(under) = last.and_then(|turn| self.under.get_mut(&turn.id)) {
            under.pass = Some(pass.clone());
        }
    }
}

/// A summary of the older messages that the core made by itself, and that went well.
fn is_tidying(turn: &Turn) -> bool {
    let on = &turn.execution;
    on.operation == Some(Operation::Compact) && on.automatic == Some(true) && turn.status == TurnStatus::Done
}

/// A command that the person ran, or a new session: the line of a turn stands over it.
fn is_of_nobody(message: &Message) -> bool {
    message.parts.iter().any(|part| match part {
        Part::Tool(call) => call.user_run.is_some(),
        Part::Text(text) => text.more.contains_key("newConversation"),
        _ => false,
    })
}

/// What a turn leaves out, read again only when something was done in it.
fn known(open: &Conversation, turn: &Turn, items: &[usize], reads: Reads, was: &Shapes) -> (u64, Rc<Read>) {
    let said: Vec<_> = items.iter().map(|item| &open.messages[*item]).collect();
    let mut key = DefaultHasher::new();
    (reads, said.len(), said.iter().map(|message| message.done).max()).hash(&mut key);
    let key = key.finish();
    let known = was.read.get(&turn.id).filter(|(of, _)| *of == key).cloned();
    known.unwrap_or_else(|| (key, Rc::new(read(turn, &said, reads))))
}

#[cfg(test)]
mod tests;
