//! What another app gave to this one, until the person opens the conversation that it is for: it goes in the box there,
//! and nothing of it is sent by itself.

use crate::{
    app::{Seat, Shown},
    files::Given,
};
use std::mem;

/// How many bytes wait at most, all files together.
pub const MOST: usize = 128 << 20;
/// The letters that are shown of a text.
const FIRST: usize = 100;

/// What was given at once.
#[derive(Debug)]
struct Share {
    number: i32,
    text: String,
    files: Vec<Given>,
    /// How many of its files are not read yet, and how many more never are.
    comes: usize,
    rest: usize,
    /// Android ended this app since, and kept only some of it.
    cut: bool,
}

/// What goes in a box.
#[derive(Debug, Default)]
pub struct Whole {
    pub text: String,
    pub files: Vec<Given>,
    /// The names of those that could not be read, and how many others are left out.
    pub lost: Vec<String>,
    pub rest: usize,
}

/// The box of one conversation, on one machine.
type Place = (Seat, Shown);

/// The box that it goes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    Nowhere,
    /// That of the conversation the person just opened, which is on screen next.
    Next,
    To(Place),
}

#[derive(Debug)]
pub struct Handed {
    all: Vec<Share>,
    last: i32,
    /// The list was shown for it.
    listed: bool,
    /// The box that was open before it came is not the one it is for.
    goes: Goes,
    /// The person takes a step back, which chooses nothing.
    back: bool,
    /// The box that is on screen, and in which pass it was drawn.
    seen: Option<(Place, u64)>,
}

/// What the person has left to do for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants {
    /// To say where it goes.
    Place,
    /// Nothing: it goes in the box on screen as soon as it is read.
    Time,
    /// To come back to the conversation it is for.
    Return,
}

/// What a person is told of it.
#[derive(Debug, PartialEq, Eq)]
pub struct About {
    /// The name of its first file, or how its text begins.
    pub first: Option<String>,
    pub files: usize,
    pub wants: Wants,
    /// The box on screen can have it, and is not the one it is for yet.
    pub is_here: bool,
    /// Some of it was lost.
    pub is_cut: bool,
}

impl Handed {
    pub const NONE: Self =
        Self { all: Vec::new(), last: 0, listed: false, goes: Goes::Nowhere, back: false, seen: None };

    /// One more goes with what still waits, and the list is shown again. The first of its files come later, with the
    /// number that it has here.
    pub fn begins(&mut self, text: String, (comes, rest): (usize, usize), cut: bool) -> i32 {
        self.last += 1;
        (self.listed, self.goes) = (false, Goes::Nowhere);
        self.all.push(Share { number: self.last, text, files: Vec::new(), comes, rest, cut });
        self.last
    }

    /// One of these files, unless the person wants none of it anymore.
    pub fn gives(&mut self, number: i32, file: Given) -> bool {
        let held = self.weight();
        let Some(share) = self.all.iter_mut().find(|share| share.number == number) else { return false };
        share.files.push(if held + weight(&file) > MOST { Given::Lost(file.name()) } else { file });
        share.comes = share.comes.saturating_sub(1);
        true
    }

    /// How many bytes wait.
    pub fn weight(&self) -> usize {
        self.all.iter().flat_map(|share| &share.files).map(weight).sum()
    }

    pub fn waits(&self) -> bool {
        !self.all.is_empty()
    }

    /// Whether the files of this one are still wanted.
    pub fn wants(&self, number: i32) -> bool {
        self.all.iter().any(|share| share.number == number)
    }

    /// Whether it came since this was asked last.
    pub fn arrives(&mut self) -> bool {
        self.waits() && !mem::replace(&mut self.listed, true)
    }

    /// Hears that the person went to a conversation. It stays for the first one, which can take its time to be read.
    pub fn opens(&mut self) {
        if !mem::take(&mut self.back) && self.waits() && self.goes == Goes::Nowhere {
            self.goes = Goes::Next;
        }
    }

    /// Hears which conversation that is, whose box can take its time to be on screen.
    pub fn leads(&mut self, place: Place) {
        if self.goes == Goes::Next && place.1.has_box() && place.1 != Shown::Nothing {
            self.goes = Goes::To(place);
        }
    }

    /// Hears that the conversation that opens next is only one step back.
    pub fn goes_back(&mut self) {
        self.back = true;
    }

    /// What is written in this box is in another one from now on.
    pub fn moves(&mut self, from: Place, to: Place) {
        if self.goes == Goes::To(from) {
            self.goes = Goes::To(to);
        }
    }

    /// Hears what the drafts of this machine are called by now.
    pub fn renames(&mut self, seat: Seat, named: impl Fn(Shown) -> Shown) {
        if let Goes::To((at, shown)) = &mut self.goes
            && *at == seat
        {
            *shown = named(*shown);
        }
    }

    /// Has it go in the box on screen.
    pub fn adds(&mut self) {
        self.goes = self.seen.map_or(self.goes, |(place, _)| Goes::To(place));
    }

    /// Hears that this conversation is on screen without a box, which it cannot be for.
    pub fn misses(&mut self, place: Place) {
        self.seen = None;
        if self.goes == Goes::Next || self.goes == Goes::To(place) {
            self.goes = Goes::Nowhere;
        }
    }

    /// Hears that this conversation is no more: another one is to be chosen.
    pub fn loses(&mut self, place: Place) {
        if self.goes == Goes::To(place) {
            self.goes = Goes::Nowhere;
        }
    }

    /// Hears that the machine of this seat is gone: what was chosen there is to be chosen again.
    pub fn departs(&mut self, seat: Seat) {
        self.seen = self.seen.filter(|((at, _), _)| *at != seat);
        if matches!(self.goes, Goes::To((at, _)) if at == seat) || self.goes == Goes::Next {
            self.goes = Goes::Nowhere;
        }
    }

    /// All of it, once it is read, when it is for the box of this conversation, which is on screen in this pass.
    pub fn take(&mut self, place: Place, pass: u64) -> Option<Whole> {
        self.seen = Some((place, pass));
        if self.goes == Goes::Next {
            self.goes = Goes::To(place);
        }
        if self.goes != Goes::To(place) || !self.waits() || self.all.iter().any(|share| share.comes > 0) {
            return None;
        }
        self.goes = Goes::Nowhere;
        let mut whole = Whole::default();
        for share in self.all.drain(..) {
            whole.text += if whole.text.is_empty() || share.text.is_empty() { "" } else { "\n" };
            whole.text += &share.text;
            whole.rest += share.rest;
            for file in share.files {
                if let Given::Lost(name) = file { whole.lost.push(name) } else { whole.files.push(file) }
            }
        }
        Some(whole)
    }

    /// Lets go of all of it.
    pub fn leaves(&mut self) {
        self.all.clear();
        self.goes = Goes::Nowhere;
    }

    /// What is said of it in this pass.
    pub fn about(&self, pass: u64) -> Option<About> {
        // What is drawn after the card was there in the pass before.
        let here = self.seen.filter(|(_, seen)| pass.saturating_sub(*seen) <= 1).map(|(place, _)| place);
        let wants = match self.goes {
            Goes::Nowhere => Wants::Place,
            Goes::To(place) if here != Some(place) => Wants::Return,
            Goes::Next | Goes::To(_) => Wants::Time,
        };
        let named = self.all.iter().flat_map(|share| &share.files).map(Given::name);
        let lines = self.all.iter().flat_map(|share| share.text.lines()).map(str::trim);
        let said = lines.filter(|line| !line.is_empty()).map(|line| line.chars().take(FIRST).collect());
        self.waits().then(|| About {
            first: named.chain(said).next(),
            files: self.all.iter().map(|share| share.files.len() + share.comes + share.rest).sum(),
            wants,
            is_here: here.is_some() && wants != Wants::Time,
            is_cut: self.all.iter().any(|share| share.cut),
        })
    }
}

pub fn weight(file: &Given) -> usize {
    if let Given::Bytes(_, bytes) = file { bytes.len() } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::ThreadId;

    fn file(name: &str) -> Given {
        Given::Bytes(name.into(), vec![1])
    }

    fn place(thread: ThreadId) -> Place {
        (Seat::default(), Shown::Thread(thread))
    }

    #[test]
    fn what_another_app_gives_waits_for_the_person_to_choose() {
        let (open, chosen) = (place(ThreadId::new()), place(ThreadId::new()));
        let mut handed = Handed::NONE;
        handed.opens();
        assert!(!handed.arrives() && handed.about(0).is_none() && handed.take(open, 0).is_none());
        let first = handed.begins("\n Look at this\nand here".into(), (0, 0), false);
        assert!(handed.arrives() && !handed.arrives());
        assert!(handed.take(open, 1).is_none(), "the box that was open is not the one it is for");
        let about = |handed: &Handed| handed.about(2).map(|about| (about.first.unwrap(), about.files)).unwrap();
        assert_eq!(about(&handed), ("Look at this".into(), 0));
        handed.opens();
        let second = handed.begins(String::new(), (1, 0), false);
        assert!(first != second && handed.take(open, 2).is_none(), "the list is shown again for what came since");
        assert!(handed.arrives());
        assert!(handed.gives(second, file("b.png")));
        assert_eq!(about(&handed), ("b.png".into(), 1));
        handed.opens();
        let whole = handed.take(chosen, 3).unwrap();
        assert_eq!((&*whole.text, whole.files.len()), ("\n Look at this\nand here", 1));
        handed.opens();
        assert!(handed.take(chosen, 4).is_none() && !handed.waits());
    }

    #[test]
    fn a_file_that_takes_its_time_goes_where_the_person_went() {
        let (chosen, other) = (place(ThreadId::new()), place(ThreadId::new()));
        let mut handed = Handed::NONE;
        let share = handed.begins(String::new(), (2, 0), false);
        let said = |handed: &Handed, pass| handed.about(pass).map(|about| (about.files, about.wants, about.is_here));
        assert_eq!(said(&handed, 1), Some((2, Wants::Place, false)), "it is said before it is read");
        handed.opens();
        assert_eq!(said(&handed, 1), Some((2, Wants::Time, false)));
        assert!(handed.gives(share, file("a.png")) && handed.take(chosen, 2).is_none());
        assert_eq!(said(&handed, 2), Some((2, Wants::Time, false)));
        // They look at another one meanwhile.
        handed.opens();
        assert!(handed.gives(share, Given::Lost("b.png".into())));
        assert!(handed.take(other, 3).is_none(), "it is for the one they opened first");
        assert_eq!(said(&handed, 3), Some((2, Wants::Return, true)));
        assert_eq!(said(&handed, 9), Some((2, Wants::Return, false)), "a page without a box is there by now");
        let whole = handed.take(chosen, 10).unwrap();
        assert_eq!((whole.files.len(), whole.lost), (1, vec!["b.png".to_string()]));
        assert!(!handed.gives(share, file("c.png")), "it is in the box already");
        let share = handed.begins("a".into(), (1, 0), false);
        assert!(handed.wants(share));
        handed.leaves();
        assert!(!handed.wants(share) && !handed.gives(share, file("a.png")) && !handed.waits());
    }

    #[test]
    fn a_conversation_without_a_box_is_not_the_one_it_is_for() {
        let (archived, open) = (place(ThreadId::new()), place(ThreadId::new()));
        let mut handed = Handed::NONE;
        handed.begins("a".into(), (0, 0), false);
        handed.opens();
        handed.misses(archived);
        assert_eq!(handed.about(1).map(|about| (about.wants, about.is_here)), Some((Wants::Place, false)));
        assert!(handed.take(open, 2).is_none(), "nobody chose that one");
        assert_eq!(handed.about(2).map(|about| (about.wants, about.is_here)), Some((Wants::Place, true)));
        handed.adds();
        assert_eq!(handed.take(open, 3).map(|whole| whole.text).as_deref(), Some("a"));
    }

    #[test]
    fn all_that_waits_is_no_more_than_a_phone_holds() {
        let mut handed = Handed::NONE;
        let share = handed.begins(String::new(), (3, 0), false);
        for name in ["a", "b", "c"] {
            assert!(handed.gives(share, Given::Bytes(name.into(), vec![0; MOST / 2])));
        }
        handed.opens();
        let whole = handed.take(place(ThreadId::new()), 0).unwrap();
        assert_eq!((whole.files.len(), whole.lost), (2, vec!["c".to_string()]));
    }
    #[test]
    fn it_goes_along_with_what_is_written_and_a_step_back_chooses_nothing() {
        let (draft, begun) = (place(ThreadId::new()), place(ThreadId::new()));
        let mut handed = Handed::NONE;
        let share = handed.begins(String::new(), (1, 2), false);
        handed.goes_back();
        handed.opens();
        assert!(handed.take(begun, 1).is_none() && handed.about(1).is_some_and(|about| about.wants == Wants::Place));
        handed.opens();
        assert!(handed.take(draft, 2).is_none(), "it is not read yet");
        handed.moves(begun, draft);
        handed.renames(draft.0, |shown| if shown == draft.1 { begun.1 } else { shown });
        handed.loses(draft);
        assert!(handed.gives(share, file("a.png")) && handed.take(draft, 3).is_none());
        let whole = handed.take(begun, 4).unwrap();
        assert_eq!((whole.files.len(), whole.rest), (1, 2));
        handed.begins("a".into(), (0, 0), false);
        handed.adds();
        handed.departs(begun.0);
        assert_eq!(handed.about(4).map(|about| (about.wants, about.is_here)), Some((Wants::Place, false)));
        assert!(handed.take(begun, 5).is_none(), "another machine is there now");
        for shown in [Shown::Nothing, begun.1] {
            handed.opens();
            handed.leads((begun.0, shown));
            handed.departs(begun.0);
            assert!(handed.take(draft, 6).is_none(), "it left before its box was there");
        }
        handed.opens();
        handed.leads(begun);
        assert!(handed.take(draft, 7).is_none() && handed.take(begun, 8).is_some());
    }
}
