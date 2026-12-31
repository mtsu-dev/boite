//! Which of the questions that wait in a conversation has the box, and the way from one to another.

use super::Composer;
use crate::{
    app::{Order, Shown},
    asks::answers,
    sheet::{Look, Setter, Sheet, meta},
    store::{Request, Store},
    texts::{NEXT_QUESTION, PREVIOUS_QUESTION, Text},
    theme::{Face, TEXT_META, Theme, icon, pad},
};
use api::{
    QuestionId, ThreadId, Time,
    composer::Queued,
    questions::{Question, told},
};
use egui::{Align2, Context, Id, Rect, Vec2, pos2};
use std::collections::{HashMap, HashSet};

const WHICH: Text = Text("Question {at} of {all}", "Question {at} sur {all}");
const THEN: Text = Text("Next: {}", "Ensuite : {}");
/// How high the row over a question is, when others wait with it.
pub(super) const PAGER: f32 = 42.0;
const ARROW: f32 = 32.0;

/// What the person made of the questions so far.
#[derive(Default)]
pub(super) struct Asked {
    /// Those of each conversation that was in view.
    waits: HashMap<ThreadId, Waits>,
    /// The options chosen for each, and not sent yet.
    picked: HashMap<QuestionId, Vec<String>>,
    /// Those whose answer is on its way: another one would come before it, or after the question is over.
    going: HashSet<QuestionId>,
}

/// The questions that wait in a conversation.
#[derive(Default)]
struct Waits {
    /// The one over the box.
    on: Option<QuestionId>,
    /// Those that waited the last time, in their order.
    all: Vec<QuestionId>,
    folded: bool,
    /// Every one that was here: another one is new.
    known: HashSet<QuestionId>,
    /// The one that the box answered last.
    answered: Option<QuestionId>,
    /// Those that the box does not answer. What is written goes to the agent as a message.
    left: HashMap<QuestionId, Left>,
}

/// What the person does as questions come.
#[derive(Clone, Copy, Default)]
pub(super) struct Hand {
    /// The box holds something.
    pub written: bool,
    /// They are not done there.
    pub writes: bool,
    /// When they began what it holds.
    pub began: Option<Time>,
    /// The pointer is over the card, whose buttons then stay where they are.
    pub points: bool,
}

/// Why the box does not answer a question.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Left {
    /// It came while the person wrote something else, which Enter is to send. It has the box once they are done.
    Later,
    /// The person folded it to write a message. It has the box again when they say so.
    Aside,
}

impl Waits {
    /// The one that is over the box stays there when others come. After its answer comes the one that was after it, else
    /// the first.
    fn follow(&mut self, all: &[(QuestionId, Time)], hand: Hand) {
        let Hand { written, writes, began, points } = hand;
        for (asked, since) in all {
            // The window may have begun after both. What was begun once the question was there can be its answer.
            let is_after = !written || began.is_none_or(|began| since.0 > began.0);
            if self.known.insert(*asked) && writes && is_after {
                self.left.entry(*asked).or_insert(Left::Later);
            }
        }
        let all: Vec<_> = all.iter().map(|(asked, _)| *asked).collect();
        self.left.retain(|asked, why| all.contains(asked) && (writes || points || *why == Left::Aside));
        if self.on.is_none_or(|on| !all.contains(&on)) {
            let mut after = self.all.iter().skip_while(|id| Some(**id) != self.on).skip(1);
            let next = after.find(|id| all.contains(id)).or(all.first()).copied();
            // What is written was for the one that went, unless that has its answer.
            if let Some(next) = next.filter(|_| written && self.on != self.answered) {
                self.left.entry(next).or_insert(Left::Later);
            }
            // The first that is followed may be the one that was folded already.
            let is_aside = next.is_some_and(|next| self.left.get(&next) == Some(&Left::Aside));
            (self.folded, self.on) = (self.folded && self.on.is_none() && is_aside, next);
        }
        self.all = all;
    }
}

impl Asked {
    /// Sees what waits in the conversation in view. Says whether one of them is there to have the box later.
    pub(super) fn follow(&mut self, store: &Store, thread: ThreadId, hand: Hand) -> bool {
        let asks = |id| store.requests.iter().any(|asked| asked.question().is_some_and(|asked| asked.id == id));
        self.picked.retain(|id, _| asks(*id));
        self.going.retain(|id| asks(*id));
        let all = store.questions(thread);
        let all: Vec<_> = all.iter().filter_map(|asked| asked.question()).map(|one| (one.id, one.created_at)).collect();
        // Those of a machine that is away come back.
        if all.is_empty() {
            return false;
        }
        let waits = self.waits.entry(thread).or_default();
        waits.follow(&all, hand);
        waits.left.values().any(|why| *why == Left::Later)
    }

    pub(super) fn picked(&self, asked: QuestionId) -> &[String] {
        self.picked.get(&asked).map_or(&[], |picked| picked)
    }

    /// Picks an option, or lets go of it.
    pub(super) fn pick(&mut self, asked: QuestionId, option: String, multiple: bool) {
        let picked = self.picked.entry(asked).or_default();
        let is_new = !picked.contains(&option);
        picked.retain(|known| multiple && *known != option);
        picked.extend(is_new.then_some(option));
    }

    /// The box answers it: what is written from now on is for the next one.
    pub(super) fn answered(&mut self, thread: ThreadId, asked: QuestionId) {
        self.waits.entry(thread).or_default().answered = Some(asked);
    }

    pub(super) fn is_going(&self, asked: QuestionId) -> bool {
        self.going.contains(&asked)
    }

    /// Its answer leaves. Says whether none had before.
    pub(super) fn goes(&mut self, asked: QuestionId) -> bool {
        self.going.insert(asked)
    }

    /// The core did not take the answer. What comes back in the box is for no other question.
    pub(super) fn refused(&mut self, thread: Option<ThreadId>, asked: QuestionId) {
        self.going.remove(&asked);
        let Some(waits) = thread.and_then(|thread| self.waits.get_mut(&thread)) else { return };
        waits.answered.take_if(|answered| *answered == asked);
        if let Some(on) = waits.on.filter(|on| *on != asked) {
            waits.left.entry(on).or_insert(Left::Later);
        }
    }

    /// Whether what is over the box of a conversation is folded.
    pub(super) fn is_folded(&self, thread: ThreadId) -> bool {
        self.waits.get(&thread).is_some_and(|waits| waits.folded)
    }

    /// Folds it, and what is written goes to the agent; or unfolds it.
    pub(super) fn fold(&mut self, (thread, asked): (ThreadId, QuestionId), folded: bool) {
        let waits = self.waits.entry(thread).or_default();
        waits.folded = folded;
        if folded {
            // The one in view may not have been followed yet.
            waits.left.extend(waits.all.iter().chain([&asked]).map(|asked| (*asked, Left::Aside)));
        }
    }
}

impl Composer {
    /// The question over the box of a conversation: one of its own, or of a subagent.
    pub fn over<'a>(&self, store: &'a Store, thread: ThreadId) -> Option<&'a Request> {
        let all = store.questions(thread);
        let on = self.asked.waits.get(&thread).and_then(|waits| waits.on);
        let on = all.iter().find(|asked| on.is_some() && asked.question().map(|asked| asked.id) == on);
        on.or(all.first()).copied()
    }

    /// What is answered by what a person writes in a conversation: the question over its box, else the call that waits.
    /// None of a subagent is, nor one that the person cannot see, nor any while a message is replaced.
    pub fn asked<'a>(&self, store: &'a Store, thread: ThreadId) -> Option<&'a Request> {
        let waits = self.asked.waits.get(&thread);
        let takes = |asked: &Question| {
            let is_left = waits.is_some_and(|waits| waits.folded || waits.left.contains_key(&asked.id));
            asked.allow_text && asked.thread_id == thread && !is_left
        };
        let replaces = self.drafts.get(Shown::Thread(thread)).is_some_and(|written| written.instead.is_some());
        let over = self.over(store, thread).filter(|over| !replaces && over.question().is_some_and(takes));
        let calls = || store.requests.iter().rfind(|asked| asked.question().is_none() && asked.thread() == thread);
        over.or_else(calls)
    }

    /// Goes to another of the questions that wait. The box answers it, unless the person put it aside.
    pub fn turn_to(&mut self, thread: ThreadId, asked: QuestionId) {
        let waits = self.asked.waits.entry(thread).or_default();
        waits.on = Some(asked);
        waits.left.retain(|left, why| *left != asked || *why == Left::Aside);
    }

    /// Has the box answer the question that is over it.
    pub fn answer(&mut self, ctx: &Context, thread: ThreadId, asked: QuestionId) {
        let waits = self.asked.waits.entry(thread).or_default();
        waits.left.remove(&asked);
        (waits.on, waits.folded) = (Some(asked), false);
        self.reply(ctx);
    }

    /// An answer of picks alone leaves. Says whether none had before.
    pub fn answers(&mut self, asked: QuestionId) -> bool {
        self.asked.goes(asked)
    }

    /// Whether the answer to a question is on its way.
    pub fn has_answer(&self, asked: QuestionId) -> bool {
        self.asked.is_going(asked)
    }

    /// The core did not take an answer, whose words come back where they were written.
    pub fn not_answered(&mut self, asked: QuestionId, given: Option<(Shown, Queued)>) {
        self.asked.refused(given.as_ref().and_then(|(shown, _)| shown.thread()), asked);
        if let Some((shown, given)) = given {
            self.drafts.of(shown).not_begun(given);
        }
    }

    /// The answer made of what was picked for the question over the box, which only takes what is written for another.
    pub(super) fn picks(&self, store: &Store, thread: ThreadId) -> Option<Order> {
        let asked = self.over(store, thread)?.question()?;
        let picked = self.asked.picked(asked.id);
        let goes = asked.thread_id == thread && !picked.is_empty() && !self.asked.is_folded(thread);
        goes.then(|| answers::options(asked, picked.to_vec()))
    }
}

/// The row over a question that is not alone: which one it is, the way to the others, and what the next one asks.
/// Nothing for one that is.
pub(super) fn pager(set: &Setter, store: &Store, (thread, on): (ThreadId, &Request), width: f32) -> Sheet {
    let (words, theme, mut sheet) = (set.words, set.theme, Sheet::default());
    let all = store.questions(thread);
    let Some(at) = all.iter().position(|asked| asked.which() == on.which()).filter(|_| all.len() > 1) else {
        return sheet;
    };
    let middle = PAGER - ARROW / 2.0;
    let arrow = |left: f32, mark: char, name: Text, to: usize, sheet: &mut Sheet| {
        let place = Rect::from_min_size(pos2(left, PAGER - ARROW), Vec2::splat(ARROW));
        let to = all[to % all.len()].question().map(|asked| Order::Question(asked.id));
        to.into_iter().for_each(|order| sheet.press(place, words.say(name), Look::Bare, order));
        sheet.hint(words.say(name));
        sheet.mark(Align2::CENTER_CENTER, place.center(), set.icon(mark, 16.0, theme.muted));
        place.right()
    };
    let left = arrow(pad::IN - 8.0, icon::CHEVRON_LEFT, PREVIOUS_QUESTION, at + all.len() - 1, &mut sheet);
    let which = words.say(WHICH).replace("{at}", &(at + 1).to_string()).replace("{all}", &all.len().to_string());
    let which = meta(set, which, theme.muted);
    let left = left + 4.0;
    let right = left + which.size().x + 4.0;
    sheet.text(pos2(left, middle - which.size().y / 2.0), which);
    let right = arrow(right, icon::CHEVRON_RIGHT, NEXT_QUESTION, at + 1, &mut sheet) + 8.0;
    if let Some(next) = all.get(at + 1).and_then(|asked| asked.question()) {
        let format = Theme::text(Face::Text, TEXT_META, theme.subtle);
        let then = set.line(words.fill(THEN, told::head(&next.text)), format, (width - right - pad::IN).max(0.0));
        sheet.text(pos2(right, middle - then.size().y / 2.0), then);
    }
    sheet.size.y = PAGER;
    sheet.about(Id::unique(("pager", thread)));
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::Instead;
    use api::{MessageId, TurnId};
    use serde_json::json;

    fn asks(thread: ThreadId, allow_text: bool) -> Store {
        let asked = json!({ "id": QuestionId::new(), "threadId": thread, "turnId": TurnId::new(), "text": "Which?",
            "options": [], "allowText": allow_text, "multiple": false, "createdAt": 0 });
        let asked = Request::Question(Box::new(serde_json::from_value(asked).unwrap()));
        Store { requests: vec![asked], ..Store::default() }
    }

    #[test]
    fn the_box_answers_only_what_takes_words() {
        let (thread, mut composer) = (ThreadId::new(), Composer::default());
        let store = asks(thread, true);
        assert!(composer.asked(&store, thread).is_some());
        let closed = asks(thread, false);
        assert!(composer.asked(&closed, thread).is_none() && composer.over(&closed, thread).is_some());
        // What is written takes the place of a message.
        composer.drafts.of(Shown::Thread(thread)).instead = Some(Instead::Sent(MessageId::new(), false));
        assert!(composer.asked(&store, thread).is_none() && composer.over(&store, thread).is_some());
    }

    #[test]
    fn what_was_written_for_one_question_is_not_for_the_next() {
        let [one, two, three] = [1, 2, 3].map(|since| (QuestionId::new(), Time(since)));
        let (rests, writes) =
            (Hand::default(), Hand { written: true, writes: true, began: Some(Time(0)), points: false });
        let mut waits = Waits::default();
        waits.follow(&[one, two], rests);
        assert!(waits.on == Some(one.0) && waits.left.is_empty());
        // Another device answered it, while the person wrote here.
        waits.follow(&[two], writes);
        assert!(waits.on == Some(two.0) && waits.left.contains_key(&two.0));
        waits.follow(&[two], Hand { points: true, ..rests });
        assert!(waits.left.contains_key(&two.0), "no button moves under the pointer");
        waits.follow(&[two], rests);
        assert!(waits.left.is_empty(), "the box is empty: it is for this one");
        // Answered from here, what follows is for the next.
        waits.follow(&[two, three], rests);
        waits.answered = Some(two.0);
        waits.follow(&[three], writes);
        assert!(waits.on == Some(three.0) && waits.left.is_empty());
    }

    #[test]
    fn a_window_that_begins_knows_which_question_came_first() {
        let [old, new] = [1, 3].map(|since| (QuestionId::new(), Time(since)));
        let mut waits = Waits::default();
        waits.follow(&[old, new], Hand { written: true, writes: true, began: Some(Time(2)), points: false });
        assert_eq!(waits.left.keys().collect::<Vec<_>>(), [&new.0]);
    }

    #[test]
    fn a_question_folded_before_the_box_is_known_stays_aside() {
        let (thread, one) = (ThreadId::new(), (QuestionId::new(), Time(1)));
        let mut asked = Asked::default();
        asked.fold((thread, one.0), true);
        let waits = asked.waits.get_mut(&thread).unwrap();
        waits.follow(&[one], Hand { written: true, writes: true, began: Some(Time(0)), points: false });
        assert!(waits.folded && waits.left.get(&one.0) == Some(&Left::Aside));
        // The one that was folded got its answer elsewhere before the box was known.
        let next = (QuestionId::new(), Time(2));
        let mut asked = Asked::default();
        asked.fold((thread, one.0), true);
        let waits = asked.waits.get_mut(&thread).unwrap();
        waits.follow(&[next], Hand::default());
        assert!(!waits.folded && waits.on == Some(next.0) && waits.left.is_empty());
    }

    #[test]
    fn what_comes_back_is_not_for_the_question_after() {
        let (thread, [one, two]) = (ThreadId::new(), [1, 2].map(|since| (QuestionId::new(), Time(since))));
        let mut asked = Asked::default();
        asked.waits.entry(thread).or_default().follow(&[one, two], Hand::default());
        asked.answered(thread, one.0);
        assert!(asked.goes(one.0) && !asked.goes(one.0), "one answer leaves, once");
        asked.waits.entry(thread).or_default().follow(&[two], Hand::default());
        asked.refused(Some(thread), one.0);
        assert!(asked.waits[&thread].left.contains_key(&two.0) && !asked.is_going(one.0));
    }
}
