//! The rules that keep what agents start out of the way of a person: their windows stay behind, and they play nothing.
//!
//! What the system has to do for it is behind two traits, so the tests here show no window and make no sound.

use crate::frame::News;
use std::time::{Duration, Instant};

/// Processes that start together share one look at what plays, this long after the last.
const GAP: Duration = Duration::from_millis(100);
/// How often to look while one of them has something to play: the system does not tell of one that was made loud again.
const PLAYS: Duration = Duration::from_secs(1);
/// How often to look at all where the system tells of what is new, for the time it does not.
const RESTS: Duration = Duration::from_secs(30);

/// What the windows of a system can be asked and told.
pub trait Screen {
    /// The process and the thread that a window is of. `None` once it is closed.
    fn owner(&self, window: isize) -> Option<(u32, u32)>;
    fn title(&self, window: isize) -> String;
    /// Puts it behind all the others.
    fn send_back(&self, window: isize);
    /// Gives a window the keyboard again. Whether the system allowed that.
    fn bring_back(&self, window: isize, thread: u32) -> bool;
}

/// The window a person works in.
#[derive(Default)]
pub struct Front {
    theirs: Option<(isize, u32)>,
    /// It comes to the front once more, because it was brought back.
    brought: Option<isize>,
}

impl Front {
    /// A window came to the front. That of an agent goes behind the others, and this says so.
    pub fn came(
        &mut self,
        window: isize,
        screen: &impl Screen,
        whose: impl Fn(u32) -> Option<String>,
        wanted: bool,
    ) -> Option<News> {
        if self.brought.take_if(|brought| *brought == window).is_some() {
            return None;
        }
        let (pid, thread) = screen.owner(window)?;
        let Some(whose) = whose(pid) else {
            self.theirs = Some((window, thread));
            return None;
        };
        if !wanted {
            return None;
        }
        // Read first: nobody knows what it becomes behind the others.
        let title = screen.title(window);
        screen.send_back(window);
        let before = self.theirs.filter(|(window, thread)| screen.bring_back(*window, *thread));
        self.brought = before.map(|(window, _)| window);
        Some(News::Pushed { whose, pid, title, restored: before.is_some() })
    }
}

/// What a process plays, or may play.
pub trait Voice {
    fn process(&self) -> u32;
    /// `None` when it does not say.
    fn is_silent(&self) -> Option<bool>;
    /// Whether it is so now.
    fn silence(&self, silent: bool) -> bool;
}

/// What is held silent. Windows remembers that for the next run of the same program, so each gets its sound back.
pub struct Hush<V> {
    held: Vec<(u32, V)>,
    looked: Option<Instant>,
    stirred: Option<Instant>,
    /// The last look found something of an agent.
    plays: bool,
}

impl<V> Default for Hush<V> {
    fn default() -> Self {
        Self { held: vec![], looked: None, stirred: None, plays: false }
    }
}

impl<V: Voice> Hush<V> {
    /// Something may play that did not before.
    pub fn stir(&mut self, now: Instant) {
        self.stirred.get_or_insert_with(|| self.looked.map_or(now, |looked| (looked + GAP).max(now)));
    }

    /// When to look at what plays. The system may be one that `tells` of what is new.
    pub fn next(&self, now: Instant, tells: bool) -> Instant {
        let rest = if tells && !self.plays { RESTS } else { PLAYS };
        let later = self.looked.map_or(now, |looked| looked + rest);
        self.stirred.map_or(later, |stirred| stirred.min(later))
    }

    /// Silences what is an agent's among all that may play.
    pub fn look(&mut self, all: Vec<V>, whose: impl Fn(u32) -> Option<String>, now: Instant) -> Vec<News> {
        (self.looked, self.stirred, self.plays) = (Some(now), None, false);
        let mut news = vec![];
        for voice in all {
            let pid = voice.process();
            let Some(whose) = whose(pid) else { continue };
            self.plays = true;
            // One that is silent already is held here, or a person did it.
            if voice.is_silent() == Some(false) && voice.silence(true) {
                news.push(News::Muted { whose, pid });
                self.held.push((pid, voice));
            }
        }
        news
    }

    /// Gives its sound back to all that is no agent's any more.
    pub fn keep(&mut self, whose: impl Fn(u32) -> Option<String>) {
        self.held.extract_if(.., |(pid, _)| whose(*pid).is_none()).for_each(|(_, voice)| {
            voice.silence(false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    /// The windows 1 to 9 are of the processes 10 to 90, each with a thread one above.
    #[derive(Default)]
    struct Fake {
        did: RefCell<Vec<String>>,
        refuses: Cell<bool>,
    }

    impl Screen for Fake {
        fn owner(&self, window: isize) -> Option<(u32, u32)> {
            (window < 10).then_some((window as u32 * 10, window as u32 * 10 + 1))
        }

        fn title(&self, window: isize) -> String {
            format!("window {window}")
        }

        fn send_back(&self, window: isize) {
            self.did.borrow_mut().push(format!("back {window}"));
        }

        fn bring_back(&self, window: isize, thread: u32) -> bool {
            self.did.borrow_mut().push(format!("front {window} of {thread}"));
            !self.refuses.get()
        }
    }

    /// The processes 50 and 60 are those of an agent.
    fn whose(pid: u32) -> Option<String> {
        [50, 60].contains(&pid).then(|| "agent".into())
    }

    #[test]
    fn a_window_of_an_agent_goes_behind_the_one_a_person_works_in() {
        let (screen, mut front) = (Fake::default(), Front::default());
        let pushed = |pid, title: &str, restored| {
            Some(News::Pushed { whose: "agent".into(), pid, title: title.into(), restored })
        };
        assert_eq!(front.came(5, &screen, whose, true), pushed(50, "window 5", false), "nothing was in front before");
        assert_eq!(front.came(1, &screen, whose, true), None);
        assert_eq!(front.came(2, &screen, whose, true), None);
        screen.did.borrow_mut().clear();
        assert_eq!(front.came(6, &screen, whose, true), pushed(60, "window 6", true));
        assert_eq!(*screen.did.borrow(), ["back 6", "front 2 of 21"]);
        // The system tells of the one that was brought back, which changes nothing.
        assert_eq!(front.came(2, &screen, whose, true), None);
        assert_eq!(front.came(11, &screen, whose, true), None, "it is closed already");
        screen.refuses.set(true);
        assert_eq!(front.came(5, &screen, whose, true), pushed(50, "window 5", false));
        assert_eq!(front.came(5, &screen, whose, false), None, "a person may want them in front");
    }

    #[derive(Clone)]
    struct Sound(u32, Rc<Cell<bool>>);

    impl Voice for Sound {
        fn process(&self) -> u32 {
            self.0
        }

        fn is_silent(&self) -> Option<bool> {
            Some(self.1.get())
        }

        fn silence(&self, silent: bool) -> bool {
            self.1.set(silent);
            true
        }
    }

    #[test]
    fn an_agent_is_silent_until_it_ends_and_nobody_else_is() {
        let of = |pid| Sound(pid, Rc::new(Cell::new(false)));
        let (person, agent, by_hand) = (of(10), of(50), of(60));
        by_hand.silence(true);
        let all = || vec![person.clone(), agent.clone(), by_hand.clone()];
        let (mut hush, now) = (Hush::default(), Instant::now());
        let muted = || News::Muted { whose: "agent".into(), pid: 50 };
        assert_eq!(hush.look(all(), whose, now), [muted()]);
        assert_eq!((person.1.get(), agent.1.get()), (false, true));
        assert_eq!(hush.look(all(), whose, now), [], "it is silent already");
        agent.silence(false);
        assert_eq!(hush.look(all(), whose, now), [muted()], "it does not make itself loud again");

        hush.keep(whose);
        assert!(agent.1.get());
        hush.keep(|_| None);
        assert_eq!((agent.1.get(), by_hand.1.get()), (false, true), "what a person silenced stays so");
    }

    #[test]
    fn many_that_start_together_are_looked_at_once() {
        let (mut hush, start) = (Hush::<Sound>::default(), Instant::now());
        let after = |millis| start + Duration::from_millis(millis);
        hush.stir(start);
        assert_eq!(hush.next(start, true), start, "the first at once");
        hush.look(vec![], whose, start);
        assert_eq!((hush.next(start, true), hush.next(start, false)), (after(30_000), after(1000)));
        hush.stir(after(10));
        hush.stir(after(60));
        assert_eq!(hush.next(after(60), true), after(100), "the others together");
        hush.look(vec![Sound(50, Rc::default())], whose, after(100));
        assert_eq!(hush.next(after(100), true), after(1100), "one of them may play");
        hush.stir(after(500));
        assert_eq!(hush.next(after(500), true), after(500));
    }
}
