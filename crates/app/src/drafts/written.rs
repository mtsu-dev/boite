//! What is written in one box, and what waits there to be sent.

use super::{
    early::Early,
    going::Went,
    instead::Instead,
    queue::{failed, ids},
    undone::Past,
};
use crate::{
    app::Shown,
    files::File,
    numbered,
    waiting::Wish,
    web::points::{self, Points},
};
use api::{
    MessageId, Time,
    composer::{Choice, Draft, Input, Named, Queued, Record, Value},
    messages::Kind,
    references::PreviewReference,
};
use serde_json::Value as Any;
use std::ops::Range;

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;
/// How long nothing is written before what comes may take the box.
const REST: f64 = 1.5;
/// Where a draft says when it was begun.
const CREATED: &str = "createdAt";
/// Where a box says when what it holds was begun: a question that is older can be what it answers.
const BEGAN: &str = "beganAt";

/// The box of one conversation.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// What the text names of pages of the web.
    pub points: Points,
    pub files: Vec<File>,
    /// Those of what was sent while the core was away: it leaves once that has them.
    pub(super) owed: Vec<File>,
    /// What an undo can bring back.
    pub(super) undone: Vec<Past>,
    /// All of them show, and not only those that fit on a line.
    pub unfolded: bool,
    pub instead: Option<Instead>,
    /// The files that came with a prompt to be replaced, by their numbers.
    pub brought: Vec<u64>,
    /// What a conversation that does not exist yet will run on, once the person chose.
    pub choice: Option<Choice>,
    /// Whether it begins in a worktree of its own, once that is known.
    pub worktree: Option<bool>,
    /// What waits for the conversation to be free, as the core has it.
    pub queued: Vec<Queued>,
    /// Sent, and here until it can leave.
    pub(super) early: Vec<Early>,
    /// Sent, and not in what the core has yet.
    pub(super) leaving: Vec<Queued>,
    /// Those of them that begin a turn, for as long as they do not show in the conversation.
    pub(super) went: Vec<Went>,
    /// The one that goes in the place of what runs.
    pub(super) now: Option<String>,
    /// The record this was last the same as.
    pub(super) base: Option<Record>,
    /// When to write it down.
    pub(super) due: Option<f64>,
    /// When the person last wrote here.
    wrote: Option<f64>,
    pub(super) asked: bool,
    /// When something was first written here, for a draft: the list has the newest first.
    pub(super) since: i64,
    /// When what is here was begun. Nothing for an empty box.
    pub(super) began: i64,
    /// Its files leave no trace either.
    pub private: bool,
    /// What is on its way to the core. One that is asked for as the core goes away may wait for the next connection.
    pub(super) sent: Option<Input>,
    /// What left for the core before that went away: nobody knows whether it has it.
    pub(super) lost: Vec<Input>,
    /// Why the core would not keep it the last time.
    pub(super) refused: Option<String>,
    /// An answer took what was here: the core gives its files only as long as they are written down.
    pub(super) answers: bool,
}

impl Written {
    /// Has what was written over this box after it was left.
    #[cfg(target_arch = "wasm32")]
    pub fn add(&mut self, had: &str, written: &str, now: f64) {
        self.text = crate::composer::both(had, &self.text, written);
        self.typed(now);
    }

    pub fn typed(&mut self, now: f64) {
        (self.due, self.wrote) = (Some(now + PAUSE), Some(now));
        self.points.follow(&self.text);
        if self.since == 0 {
            self.since = Time::now().0;
        }
        self.dates();
    }

    fn dates(&mut self) {
        self.began = match self.began {
            _ if self.is_empty() => 0,
            0 => Time::now().0,
            began => began,
        };
    }

    /// When the person began what is here.
    pub fn began(&self) -> Option<Time> {
        (self.began != 0).then_some(Time(self.began))
    }

    /// Whether the core said what it has of this box, be it nothing.
    pub fn is_heard(&self) -> bool {
        self.base.is_some()
    }

    /// How long it takes, from `now`, for the person to have stopped writing here.
    pub fn rest(&self, now: f64) -> f64 {
        self.wrote.map_or(0.0, |wrote| (wrote + REST - now).max(0.0))
    }

    /// Nothing is written here, and nothing waits, nor shows as what its conversation begins with.
    pub fn is_vacant(&self) -> bool {
        self.is_blank() && self.early.is_empty()
    }

    /// Nothing is written here, and nothing waits.
    pub(super) fn is_blank(&self) -> bool {
        self.is_empty() && self.is_free()
    }

    /// Takes back what was sent and did not begin.
    pub fn cancel(&mut self) {
        self.part();
        let waiting: Vec<_> = self.queued.drain(..).chain(self.leaving.drain(..)).collect();
        waiting.into_iter().rev().for_each(|item| self.back(item));
        self.due = Some(0.0);
    }

    pub fn delete(&mut self) {
        self.owed.clear();
        self.queued.clear();
        self.leaving.clear();
        self.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty() && self.points.pins().next().is_none()
    }

    /// Whether nothing waits here and nothing is replaced.
    pub fn is_free(&self) -> bool {
        self.queued.is_empty() && self.leaving.is_empty() && self.instead.is_none()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.points.clear();
        self.files.clear();
        self.undone.clear();
        self.unfolded = false;
        self.brought.clear();
        (self.instead, self.since, self.began) = (None, 0, 0);
        self.due = Some(0.0);
    }

    /// Whether the core has yet to be given a file of what was sent.
    pub const fn is_owing(&self) -> bool {
        !self.owed.is_empty()
    }

    /// Whether the core may have it as it is: what was sent names no file that it has yet to be given.
    pub(super) const fn can_leave(&self) -> bool {
        !self.answers && self.owed.is_empty()
    }

    /// Whether there is something to send, all of it with the core already. It waits for what goes in the place of a
    /// prompt.
    pub fn is_ready(&self) -> bool {
        !self.is_empty() && !self.is_going() && !self.is_coming()
    }

    /// The same while the core is away, which has yet to be given some of it.
    pub fn can_wait(&self) -> bool {
        let is_here = |file: &File| file.named().is_some() || file.is_waiting();
        !self.is_empty() && !self.is_going() && self.files.iter().all(is_here)
    }

    /// Empties the box: what was in it, to be sent.
    pub fn leave(&mut self) -> Queued {
        let pictures = self.pictures();
        let attachments = self.files.iter().filter_map(|file| file.named().or_else(|| file.meanwhile())).collect();
        self.owed.extend(self.files.drain(..).filter(File::is_kept));
        (self.due, self.instead, self.began) = (Some(0.0), None, 0);
        self.undone.clear();
        let mut text = std::mem::take(&mut self.text);
        let points = self.points.leave(&text);
        // Nothing but their names says no more than the pictures do.
        if numbered::is_only(&text, pictures) {
            text.clear();
        }
        let mut item = item(text.trim().to_string(), attachments);
        if !points.is_empty() {
            item.more.insert(points::FIELD.into(), points::values(&points).into());
        }
        item
    }

    /// Whether the core has it written down that each file is here.
    pub fn is_kept(&self) -> bool {
        let kept = self.input().map_or(&[][..], |input| &input.attachments);
        self.names().iter().all(|name| kept.iter().any(|file| file.asset_id == *name))
    }

    /// Empties the box into an answer. Its files stay written down until [`Self::answered`].
    pub fn answer(&mut self) -> Queued {
        let given = self.leave();
        self.answers = !given.attachments.is_empty();
        given
    }

    pub fn answered(&mut self) {
        self.answers = false;
        self.due = Some(0.0);
    }

    /// Has the core send this once the conversation is free, or in the place of what runs.
    pub fn send(&mut self, item: Queued, now: bool) {
        if now {
            self.now = Some(item.id.clone());
        }
        self.leaving.push(item);
        self.due = Some(0.0);
    }

    /// How many pictures go with it.
    pub fn pictures(&self) -> usize {
        self.files.iter().filter(|file| file.is_picture).count()
    }

    /// One of them, by the number that its name has.
    pub fn picture(&self, number: usize) -> Option<&File> {
        self.files.iter().filter(|file| file.is_picture).nth(number.checked_sub(1)?)
    }

    /// The number that the name of a file has, for a picture.
    fn numbered(&self, file: u64) -> Option<usize> {
        let at = self.files.iter().position(|one| one.number == file && one.is_picture)?;
        Some(self.files[..=at].iter().filter(|file| file.is_picture).count())
    }

    /// Writes the name of a picture in the place of a part of the text. Returns where the caret goes.
    pub fn name(&mut self, file: u64, at: Range<usize>) -> usize {
        match self.numbered(file) {
            Some(number) => numbered::insert(&mut self.text, at, number),
            None => at.end,
        }
    }

    /// Forgets the name of a file that is no picture any more, or goes. Returns where the caret goes from `caret`.
    fn unname(&mut self, file: u64, caret: usize) -> usize {
        let (count, number) = (self.pictures(), self.numbered(file));
        number.map_or(caret, |number| numbered::forget(&mut self.text, count, number, caret))
    }

    /// The core has this file, or will not take it: then the prompt that waited for it is back in the box, without it.
    pub fn settles(&mut self, number: u64, named: Option<Named>) {
        if let Some(file) = self.files.iter_mut().find(|file| file.number == number) {
            named.into_iter().for_each(|named| file.keep(named));
            return;
        }
        let Some(at) = self.owed.iter().position(|file| file.number == number) else { return };
        let file = self.owed.remove(at);
        let is_it = |one: &Named| file.stands_for(&one.asset_id);
        let sent = self.leaving.iter_mut().chain(self.early.iter_mut().map(|early| &mut early.item));
        let Some(item) = sent.into_iter().find(|item| item.attachments.iter().any(is_it)) else { return };
        if let Some(named) = named {
            item.attachments.iter_mut().filter(|one| is_it(one)).for_each(|one| *one = named.clone());
        } else {
            item.attachments.retain(|one| !is_it(one));
            let id = item.id.clone();
            self.unsend(&id).into_iter().for_each(|item| self.back(item));
        }
        self.due = Some(0.0);
    }

    /// One of its files, or of what was sent from here, by the number it has.
    pub fn file(&mut self, number: u64) -> Option<&mut File> {
        self.files.iter_mut().chain(&mut self.owed).find(|file| file.number == number)
    }

    pub fn has(&self, number: u64) -> bool {
        self.files.iter().chain(&self.owed).any(|file| file.number == number)
    }

    /// The file that a prompt names so, while the core has yet to be given it.
    pub fn owes(&self, asset: &str) -> Option<&File> {
        self.owed.iter().find(|file| file.stands_for(asset))
    }

    pub fn take_out(&mut self, file: u64, caret: usize) -> usize {
        let caret = self.unname(file, caret);
        self.files.retain(|one| one.number != file);
        self.typed(0.0);
        caret
    }

    /// Whether a file is not what it looked like.
    pub fn is_other(&self, file: u64, is_picture: bool) -> bool {
        self.files.iter().any(|one| one.number == file && one.is_picture != is_picture)
    }

    /// Learns whether a file is a picture, now that it was read. Returns where the caret goes.
    pub fn knows(&mut self, file: u64, is_picture: bool, caret: usize) -> usize {
        let Some(at) = self.files.iter().position(|one| one.number == file && one.is_picture != is_picture) else {
            return caret;
        };
        let caret = if is_picture {
            // Those after it are one more.
            let (count, before) = (self.pictures(), self.files[..at].iter().filter(|file| file.is_picture).count());
            let next = |number| Some(if number > before { number + 1 } else { number });
            numbered::follow(&mut self.text, count, caret, next)
        } else {
            self.unname(file, caret)
        };
        self.files[at].is_picture = is_picture;
        if is_picture { self.name(file, caret..caret) } else { caret }
    }

    /// Puts files before those that are here, whose names follow.
    pub fn bring(&mut self, files: Vec<File>) {
        let (count, more) = (self.pictures(), files.iter().filter(|file| file.is_picture).count());
        self.text = numbered::again(&self.text, count, |number| Some(number + more));
        drop(self.files.splice(0..0, files));
    }

    pub fn isolate(&mut self, on: bool) {
        self.worktree = Some(on);
        self.due = Some(0.0);
    }

    pub fn choose(&mut self, choice: Choice) {
        self.choice = Some(choice);
        self.due = Some(0.0);
    }

    /// Whether a file of it is not with the core yet.
    pub fn is_coming(&self) -> bool {
        self.files.iter().any(|file| file.named().is_none())
    }

    /// The same, without those that wait until the core is back.
    pub fn is_on_its_way(&self) -> bool {
        self.files.iter().any(|file| file.named().is_none() && !file.is_waiting())
    }

    /// Empties the box for another machine: its text, and its files as the core here names them. Not while some of it is on
    /// its way, or waits to be sent from here. The files stay written down until [`Self::answered`].
    pub fn hand_over(&mut self) -> Option<(String, Vec<Named>)> {
        if self.is_empty() || !self.is_free() || self.is_going() || self.is_coming() {
            return None;
        }
        let given = (std::mem::take(&mut self.text), self.named().collect());
        self.clear();
        self.answers = true;
        Some(given)
    }

    /// Gives back what the core did not take, before what was written since.
    pub fn restore(&mut self, prompt: &str) {
        self.restores(prompt, Vec::new());
    }

    /// The same, with what it names of pages.
    pub fn restores(&mut self, prompt: &str, points: Vec<PreviewReference>) {
        self.part();
        self.points.follow(&self.text);
        let since = std::mem::take(&mut self.text);
        self.text = if since.is_empty() || prompt.is_empty() {
            format!("{prompt}{since}")
        } else {
            format!("{prompt}\n{since}")
        };
        self.points.before(points, &self.text);
        self.due = Some(0.0);
        self.dates();
    }

    pub fn back(&mut self, item: Queued) {
        self.answers = false;
        // One that waited and was erased here waits again, before anything else is here.
        self.part();
        let files = item.attachments.into_iter().map(|named| {
            let here = self.owed.iter().position(|file| file.stands_for(&named.asset_id));
            here.map_or_else(|| File::known(named), |at| self.owed.remove(at))
        });
        let files = files.collect();
        self.bring(files);
        self.restores(&item.text, points::read(&item.more));
    }

    fn drop(&mut self, id: &str) {
        self.queued.retain(|item| item.id != id);
        let gone = self.unsend(id).map_or_else(Vec::new, |item| item.attachments);
        self.owed.retain(|file| !gone.iter().any(|named| file.stands_for(&named.asset_id)));
        self.due = Some(0.0);
    }

    /// Takes out one that has not left, unless it is on its way.
    pub(super) fn unsend(&mut self, id: &str) -> Option<Queued> {
        let at = self.leaving.iter().position(|item| item.id == id).filter(|_| self.sent.is_none())?;
        Some(self.leaving.remove(at))
    }

    /// Puts one that waits in the place of another.
    fn move_to(&mut self, id: &str, place: usize) {
        if let Some(at) = self.queued.iter().position(|item| item.id == id) {
            let item = self.queued.remove(at);
            self.queued.insert(place.min(self.queued.len()), item);
            self.due = Some(0.0);
        }
    }

    /// One that failed holds the others: the person wants them to go now.
    fn go_on(&mut self) {
        self.queued.iter_mut().filter_map(|item| item.request.as_mut()).for_each(|request| request.failed = None);
        self.due = Some(0.0);
    }

    /// Does what the person wants of one that waits.
    pub fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Change(id) => self.take_back(&id),
            Wish::Before(id, place) => self.move_to(&id, place),
            Wish::Drop(id) => self.drop(&id),
            Wish::Again => self.go_on(),
            Wish::Now => {
                self.now = self.queued.first().map(|item| item.id.clone());
                self.due = Some(0.0);
            }
        }
    }

    pub(super) fn input(&self) -> Option<&Input> {
        Some(&self.base.as_ref()?.value.as_ref()?.input)
    }

    /// What the core has as the choice of a conversation that does not exist yet.
    pub(super) fn chosen(record: Option<&Record>) -> Option<Choice> {
        let value = record?.value.as_ref()?;
        value.draft.as_ref().and(value.choice.clone()).flatten()
    }

    pub(super) fn isolated(record: Option<&Record>) -> Option<bool> {
        Some(record?.value.as_ref()?.draft.as_ref()?.worktree)
    }

    /// Nothing of it is worth keeping.
    fn is_bare(&self) -> bool {
        let waits = self.queued.len() + self.leaving.len();
        self.text.is_empty()
            && self.points.all().is_empty()
            && self.early.is_empty()
            && waits == 0
            && self.choice.is_none()
            && self.files.iter().all(|file| file.named().is_none() && !file.is_kept())
    }

    /// Whether the box is not what the core has.
    pub(super) fn changed(&self) -> bool {
        let none = Input::default();
        let kept = self.input().unwrap_or(&none);
        let (choice, worktree) = self.on();
        self.now.is_some()
            || self.whole() != kept.text
            || *choice != Self::chosen(self.base.as_ref())
            || !self.is_bare() && worktree != Self::isolated(self.base.as_ref()) && worktree.is_some()
            || !self.leaving.is_empty()
            || ids(&self.queued) != ids(&kept.queued)
            || failed(&self.queued) != failed(&kept.queued)
            || self.pointed() != kept.more.get(points::FIELD).and_then(Any::as_array).cloned().unwrap_or_default()
            || self.names() != kept.attachments.iter().map(|file| file.asset_id.clone()).collect::<Vec<_>>()
    }

    fn names(&self) -> Vec<String> {
        self.named().map(|file| file.asset_id).collect()
    }

    /// Takes the files of a record in the order they have there, unless other ones were given or taken out here since:
    /// `merges` says so. Those that are not with the core yet come after. Returns which one here is each picture of it.
    fn gather(&mut self, now: &[Named], merges: bool) -> Vec<Option<u64>> {
        let (mut gone, mut theirs) = (self.gone_with(), Vec::new());
        let order: Vec<_> = self.files.iter().map(|file| file.number).collect();
        let mut left = std::mem::take(&mut self.files);
        for named in now {
            let number = if let Some(at) = gone.iter().position(|id| *id == named.asset_id) {
                gone.swap_remove(at);
                None
            } else {
                let here = left.iter().position(|file| file.is(&named.asset_id)).map(|at| left.remove(at));
                let file = here.or_else(|| merges.then(|| File::known(named.clone())));
                let number = file.as_ref().map(|file| file.number);
                self.files.extend(file);
                number
            };
            if named.kind == Kind::Image {
                theirs.push(number);
            }
        }
        if merges {
            left.retain(|file| file.named().is_none());
        }
        self.files.extend(left);
        if !merges {
            self.files.sort_by_key(|file| order.iter().position(|number| *number == file.number));
        }
        theirs
    }

    /// Takes a record. What the person changed here since the last one stays, put together with what changed elsewhere.
    pub(super) fn take(&mut self, record: Record) {
        if self.base.as_ref().is_some_and(|known| known.revision >= record.revision) {
            return;
        }
        let empty = Input::default();
        let names = |files: &[Named]| files.iter().map(|file| file.asset_id.clone()).collect::<Vec<_>>();
        let (before, now) =
            (self.input().unwrap_or(&empty), record.value.as_ref().map_or(&empty, |value| &value.input));
        // What this window wrote down comes back, and the box may have been emptied since: that is the last word.
        let own = |sent: &&Input| sent.text == now.text && names(&sent.attachments) == names(&now.attachments);
        let own = self.sent.iter().chain(&self.lost).find(own);
        let (was, mine) = (own.unwrap_or(before), own.is_some());
        let (as_it_was, untouched) = (now.text == was.text, self.text == was.text);
        let same_points = points::values(self.points.all()) == points::values(&points::read(&was.more));
        let is_in = now.text.contains(&*self.text);
        let queued = self.waiting(&before.queued, &now.queued, own.map(|sent| &*sent.queued));
        let (mut points, mut more) = (self.points.clone(), points::read(&now.more));
        let (mut ours, mut given) = (self.text.clone(), now.text.clone());
        if names(&was.attachments) != names(&now.attachments) {
            let merges = self.names() == names(&was.attachments);
            let mine: Vec<_> = self.files.iter().filter(|file| file.is_picture).map(|file| file.number).collect();
            let theirs = self.gather(&now.attachments, merges);
            // Each text names the pictures as they were numbered where it was written.
            ours = points.renumbered(&ours, mine.len(), |number| self.numbered(mine[number - 1]));
            given = points::renumber(&mut more, &given, theirs.len(), |number| self.numbered(theirs[number - 1]?));
        }
        let text = if as_it_was {
            // Only what goes with it changed elsewhere.
            if same_points {
                points.clear();
                points.before(more, &given);
            }
            if untouched { given } else { ours }
        } else if untouched || is_in {
            points.clear();
            points.before(more, &given);
            given
        } else if self.text.contains(&now.text) {
            ours
        } else {
            let whole = format!("{given}\n{ours}");
            points.follow(&ours);
            points.before(more, &whole);
            whole
        };
        // The core heard of these before it went away, and nobody heard that it had.
        if self.sent.is_none() || !self.lost.is_empty() {
            let heard = ids(&now.queued);
            self.leaving.retain(|item| !heard.contains(&&*item.id));
        }
        // What this one is to begin with may have left the box since it was written down.
        if !mine && self.choice == Self::chosen(self.base.as_ref()) {
            self.choice = Self::chosen(Some(&record));
        }
        if !mine && (self.base.is_none() || self.worktree == Self::isolated(self.base.as_ref())) {
            self.worktree = Self::isolated(Some(&record)).or(self.worktree);
        }
        let created = record.value.as_ref().and_then(|value| value.draft.as_ref()?.more.get(CREATED)?.as_i64());
        self.since = created.unwrap_or(self.since);
        let began = now.more.get(BEGAN).and_then(Any::as_i64);
        (self.text, self.points, self.queued) = (text, points, queued);
        self.began = match (began, self.began) {
            _ if self.is_empty() => 0,
            (Some(began), 0) => began,
            // One that says nothing of it was begun before it was written down.
            (None, 0) => record.updated_at.0,
            (began, own) => began.map_or(own, |began| began.min(own)),
        };
        self.base = Some(record);
        self.lost.clear();
    }

    /// The whole of what the core is to keep. A box that is empty is nothing.
    pub(super) fn value(&self, shown: Shown) -> Option<Value> {
        let kept = self.base.as_ref().and_then(|record| record.value.clone());
        let attachments = self.named().collect();
        let queued: Vec<_> = self.queued.iter().chain(&self.leaving).cloned().collect();
        if self.is_bare() {
            return None;
        }
        let mut value = kept.unwrap_or_else(|| Value {
            input: Input::default(),
            draft: None,
            choice: None,
            more: Default::default(),
        });
        if let Some(project_id) = shown.draft() {
            let new = || Draft { project_id, worktree: false, incognito: None, more: Default::default() };
            let draft = value.draft.get_or_insert_with(new);
            let (choice, worktree) = self.on();
            draft.worktree = worktree.unwrap_or_default();
            draft.more.insert(CREATED.into(), self.since.into());
            value.choice = Some(choice.clone());
        }
        let paused = value.input.paused && self.leaving.is_empty() && queued.iter().any(|item| failure(item).is_some());
        let mut more = value.input.more;
        more.remove(points::FIELD);
        more.remove(BEGAN);
        if self.began != 0 && shown.thread().is_some() {
            more.insert(BEGAN.into(), self.began.into());
        }
        let points = self.pointed();
        if !points.is_empty() {
            more.insert(points::FIELD.into(), points.into());
        }
        value.input = Input { text: self.whole(), attachments, queued, paused, more };
        Some(value)
    }
}

/// Why a prompt that was sent is still here.
pub fn failure(item: &Queued) -> Option<&str> {
    item.request.as_ref()?.failed.as_deref()
}

pub fn item(text: String, attachments: Vec<Named>) -> Queued {
    Queued {
        id: MessageId::new().to_string(),
        text,
        attachments,
        after_compaction: None,
        choice: None,
        request: None,
        more: Default::default(),
    }
}
