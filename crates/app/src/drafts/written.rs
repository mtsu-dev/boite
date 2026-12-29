//! What is written in one box, and what waits there to be sent.

use super::{
    both::{both, is_longer},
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
use serde_json::{Map, Value as Any};
use std::ops::Range;

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;
/// How long nothing is written before what comes may take the box.
const REST: f64 = 1.5;
/// Where a draft says when it was begun.
const CREATED: &str = "createdAt";
/// Where a box says when what it holds was begun: a question that is older can be what it answers.
const BEGAN: &str = "beganAt";
/// How long something may be with nobody else, in seconds: a core that starts or tidies its journal takes minutes.
pub(super) const ALONE: f64 = 3.0;

/// What went to the core to be written down.
pub(super) struct Sent {
    /// Which time that was: the answer may come after another one went. Zero for a window from before.
    pub number: u64,
    /// Which connection it went on.
    pub link: u64,
    /// The one it was to take the place of.
    pub revision: u64,
    pub input: Input,
    /// Which prompt of it was to go at once.
    pub now: Option<String>,
}

/// The box of one conversation.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// What the text names of pages of the web.
    pub points: Points,
    pub files: Vec<File>,
    /// Some came from elsewhere beside others: all of them together may be too much for one prompt.
    pub joined: bool,
    /// Those that were made as light as they can be together.
    pub(super) tried: Vec<u64>,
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
    /// Taken back here before the core said that it has it: it may say so yet.
    pub(super) withdrawn: Vec<String>,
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
    began: i64,
    /// Its files leave no trace either.
    pub private: bool,
    /// What is on its way to the core.
    pub(super) sent: Option<Sent>,
    /// The same of before the core went or came back: whether it took those is not known.
    pub(super) unheard: Vec<Sent>,
    /// Why the core would not keep it the last time.
    pub(super) refused: Option<String>,
    /// Since when something here is with nobody else, neither the core nor the disk.
    alone: Option<f64>,
    /// When the person first wrote something that was not in what went to the core last.
    pub(super) newer: Option<f64>,
    /// The core did not take what is here: until it does, the disk has it.
    pub(super) is_lost: bool,
    /// Another machine takes what was here: the core gives its files only as long as they are written down.
    pub(super) answers: bool,
}

impl Written {
    pub fn typed(&mut self, now: f64) {
        (self.due, self.wrote) = (Some(now + PAUSE), Some(now));
        self.newer.get_or_insert(now);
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

    /// Was begun when a record says so.
    pub(super) fn dated(&mut self, more: &Map<String, Any>, draft: Option<&Draft>) {
        self.began = more.get(BEGAN).and_then(Any::as_i64).unwrap_or_default();
        self.since = draft.and_then(|draft| draft.more.get(CREATED)?.as_i64()).unwrap_or_default();
    }

    /// When the disk is to have what is here, should the core not have it by then.
    pub(super) fn for_disk(&self) -> Option<f64> {
        self.alone.map(|since| since + ALONE)
    }

    /// Whether the disk is to have it now.
    pub(super) fn is_alone(&mut self, now: f64) -> bool {
        if self.due.is_none() && self.sent.is_none() {
            self.alone = None;
            return false;
        }
        self.alone.get_or_insert(now);
        let is_long = self.for_disk().is_some_and(|due| due <= now);
        if is_long {
            (self.alone, self.is_lost) = (Some(now), true);
        }
        is_long
    }

    /// The core took what went that time. What was to wait or to go with it did.
    pub(super) fn has(&mut self, number: u64) {
        let Some(sent) = self.sent.iter().chain(&self.unheard).find(|sent| sent.number == number) else { return };
        self.leaving.retain(|item| sent.input.queued.iter().all(|sent| sent.id != item.id));
        // What was written since is no newer for it.
        if self.sent.as_ref().is_none_or(|last| last.number == number) {
            self.alone = self.newer;
        }
    }

    /// When the person began what is here.
    pub fn began(&self) -> Option<Time> {
        (self.began != 0).then_some(Time(self.began))
    }

    /// Whether it leaves no trace, here or there.
    pub(super) fn is_private(&self) -> bool {
        self.private || self.base.as_ref().is_some_and(|base| base.private_mode.is_some())
    }

    /// The core forgot it, its pictures too: it is given all of it again.
    pub(super) fn begins_anew(&mut self) {
        (self.base, self.due) = (None, Some(0.0));
        self.files = std::mem::take(&mut self.files).into_iter().map(File::forgotten).collect();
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
        self.withdraw();
        let waiting: Vec<_> = self.queued.drain(..).chain(self.leaving.drain(..)).collect();
        waiting.into_iter().rev().for_each(|item| self.back(item));
        self.due = Some(0.0);
    }

    /// What was sent does not go any more, should the core have it after all.
    pub(super) fn withdraw(&mut self) {
        self.withdrawn.extend(self.leaving.iter().map(|item| item.id.clone()));
    }

    pub fn delete(&mut self) {
        self.withdraw();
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

    /// Whether there is something to send, all of it with the core already. It waits for what goes in the place of a
    /// prompt.
    pub fn is_ready(&self) -> bool {
        !self.is_empty() && !self.is_going() && !self.is_coming()
    }

    /// Empties the box: what was in it, to be sent.
    pub fn leave(&mut self) -> Queued {
        let pictures = self.pictures();
        let attachments = self.files.drain(..).filter_map(|file| file.named()).collect();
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

    /// Empties the box into an answer. All of it stays written down until it is [`freed`](Self::freed).
    pub fn answer(&mut self) -> Queued {
        let given = self.leave();
        self.hold(&given);
        given
    }

    /// The other machine has all that was here.
    pub fn is_handed(&mut self) {
        self.answers = false;
        self.due = Some(0.0);
    }

    /// The core may not have done what went to it last: what was to go at once still is, before what is since.
    pub(super) fn insists(&mut self) {
        let before = self.sent.as_mut().and_then(|sent| sent.now.take());
        let waits = |id: &String| self.queued.iter().chain(&self.leaving).any(|item| item.id == *id);
        self.now = before.filter(waits).or(self.now.take());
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
        self.joined |= !self.files.is_empty() && !files.is_empty();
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

    /// Whether a file of it is not with the core yet, as it is to go.
    pub fn is_coming(&self) -> bool {
        self.joined || self.is_unweighed() || !self.files.iter().all(File::is_there)
    }

    /// Empties the box for another machine: its text, and its files as the core here names them. Not while some of it is on
    /// its way, or waits to be sent from here. The files stay written down until [`Self::is_handed`].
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
        self.bring(item.attachments.into_iter().map(File::known).collect());
        self.restores(&item.text, points::read(&item.more));
    }

    fn drop(&mut self, id: &str) {
        self.queued.retain(|item| item.id != id);
        self.take_leaving(id);
        self.due = Some(0.0);
    }

    /// One that the core may not have yet does not go any more.
    pub(super) fn take_leaving(&mut self, id: &str) -> Option<Queued> {
        let at = self.leaving.iter().position(|item| item.id == id)?;
        self.withdrawn.push(id.into());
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
    fn chosen(record: Option<&Record>) -> Option<Choice> {
        let value = record?.value.as_ref()?;
        value.draft.as_ref().and(value.choice.clone()).flatten()
    }

    fn isolated(record: Option<&Record>) -> Option<bool> {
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
            && self.files.iter().all(|file| file.named().is_none())
    }

    /// Whether the core may have something else than what is here: it never said whether it took what went before.
    pub(super) fn is_unsure(&self) -> bool {
        self.changed() || !self.unheard.is_empty()
    }

    /// Whether the box is not what the core last said it has.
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

    /// Takes the files of a record in the order they have there, unless other ones were given or taken out here since the
    /// box had those of `was`. What was given here since comes after. Returns which one here is each picture of it.
    fn gather(&mut self, was: &[String], now: &[Named]) -> Vec<Option<u64>> {
        let here: Vec<_> = self.files.iter().filter(|file| file.named().is_some()).collect();
        let merges = here.len() == was.len() && here.iter().zip(was).all(|(file, id)| file.was(id));
        let went = self.puts().flat_map(|sent| &sent.input.attachments).map(|file| &file.asset_id);
        let known: Vec<_> = was.iter().chain(went).cloned().collect();
        let (mut gone, mut theirs) = (self.gone_with(), Vec::new());
        let order: Vec<_> = self.files.iter().map(|file| file.number).collect();
        let mut left = std::mem::take(&mut self.files);
        for named in now {
            let number = if let Some(at) = gone.iter().position(|id| *id == named.asset_id) {
                gone.swap_remove(at);
                None
            } else {
                let here = left.iter().position(|file| file.was(&named.asset_id)).map(|at| left.remove(at));
                // One that is not here any more was taken out here.
                let file = here.or_else(|| (!known.contains(&named.asset_id)).then(|| File::known(named.clone())));
                let number = file.as_ref().map(|file| file.number);
                self.files.extend(file);
                number
            };
            if named.kind == Kind::Image {
                theirs.push(number);
            }
        }
        left.retain(|file| file.named().is_none() || !was.iter().any(|id| file.was(id)));
        self.files.extend(left);
        if !merges {
            // One that is new here stays behind the one that it comes after there.
            let mut last = None;
            let place = |file: File| {
                let own = order.iter().position(|number| *number == file.number);
                last = own.or(last);
                ((last, own.is_none()), file)
            };
            let mut placed: Vec<_> = self.files.drain(..).map(place).collect();
            placed.sort_by_key(|(place, _)| *place);
            self.files.extend(placed.into_iter().map(|(_, file)| file));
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
        let pointed = |input: &Input| points::values(&points::read(&input.more));
        let own = |sent: &&Sent| {
            let Input { text, attachments, .. } = &sent.input;
            let same = *text == now.text && names(attachments) == names(&now.attachments);
            same && sent.revision < record.revision && pointed(&sent.input) == pointed(now)
        };
        let own = self.puts().find(own).map(|sent| &sent.input);
        let (was, mine) = (own.unwrap_or(before), own.is_some());
        let (as_it_was, untouched) = (now.text == was.text, self.text == was.text);
        let (mut first, known) = (was.text.clone(), points::read(&was.more));
        let same_points = points::values(self.points.all()) == points::values(&known);
        let is_in = now.text.contains(&*self.text);
        let queued = self.waiting(&before.queued, &now.queued, own.map(|sent| &*sent.queued));
        let (mut points, mut more) = (self.points.clone(), points::read(&now.more));
        let (mut ours, mut given) = (self.text.clone(), now.text.clone());
        let is_renumbered = names(&was.attachments) != names(&now.attachments);
        if is_renumbered {
            let pictures =
                names(&was.attachments.iter().filter(|file| file.kind == Kind::Image).cloned().collect::<Vec<_>>());
            let mine: Vec<_> = self.files.iter().filter(|file| file.is_picture).map(|file| file.number).collect();
            let theirs = self.gather(&names(&was.attachments), &now.attachments);
            // Each text names the pictures as they were numbered where it was written.
            ours = points.renumbered(&ours, mine.len(), |number| self.numbered(mine[number - 1]));
            given = points::renumber(&mut more, &given, theirs.len(), |number| self.numbered(theirs[number - 1]?));
            first = points::renumber(&mut known.clone(), &first, pictures.len(), |number| {
                let file = self.files.iter().find(|file| file.was(&pictures[number - 1]))?;
                self.numbered(file.number)
            });
        }
        let joined = if as_it_was { None } else { self.joined(&first, &ours, &given, is_renumbered) };
        let mut is_after = false;
        let text = match joined {
            Some(whole) => whole,
            // Only what goes with it changed elsewhere.
            None if as_it_was && !untouched => ours.clone(),
            None if as_it_was || untouched || is_in => given.clone(),
            None if self.text.contains(&now.text) => ours.clone(),
            None => {
                is_after = true;
                format!("{given}\n{ours}")
            }
        };
        if same_points {
            points.clear();
            points.before(more, &given);
            points.follow(&text);
        } else if is_after {
            points.follow(&ours);
            points.before(more, &text);
        } else {
            points.join(&ours, (more, &given), &known, &text);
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
        let is_there = |id: &String| now.queued.iter().any(|item| item.id == *id);
        self.withdrawn.retain(|id| self.sent.is_some() || !self.unheard.is_empty() || is_there(id));
        // The core has it, though its answer was lost on the way: it would have it twice.
        self.leaving.retain(|item| !is_there(&item.id));
        // Those that would take the place of an earlier one are refused from now on.
        self.unheard.retain(|sent| sent.revision >= record.revision);
        self.base = Some(record);
    }

    /// The text with what was changed here and what was changed elsewhere, both since the same one. Not once all of it
    /// went elsewhere: what is still being written here stays whole.
    fn joined(&self, was: &str, ours: &str, theirs: &str, is_renumbered: bool) -> Option<String> {
        if theirs.is_empty() {
            return None;
        }
        // What went from here may have been taken, and changed there since. Nobody says so: it may not lose a word. Its
        // pictures have the numbers of then.
        let sent = self.puts().filter(|_| !is_renumbered).map(|sent| &*sent.input.text);
        let sent = sent.filter(|sent| is_longer(sent, theirs));
        sent.chain([was]).filter(|was| !was.trim().is_empty()).find_map(|was| both(was, ours, theirs))
    }

    /// What went to the core and may be what it has, the last one first.
    pub(super) fn puts(&self) -> impl Iterator<Item = &Sent> {
        self.sent.iter().chain(self.unheard.iter().rev())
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
