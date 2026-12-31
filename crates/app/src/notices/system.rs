//! The notifications of the system. They are shown from a thread of their own, begun with the first one: the service
//! that shows them can take its time.

use super::{Desk, Errand, Heard, Hears, Notice};
use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};

/// How long after each other a service that is not there is looked for again: a window that opens with the session of a
/// person can be there before it, and some desktops start theirs again now and then. A minute in all, and never much
/// longer after it came than it took to come.
const WAITS: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
    Duration::from_secs(30),
];

#[cfg(target_os = "linux")]
#[path = "system/linux.rs"]
mod shows;
#[cfg(target_os = "macos")]
#[path = "system/macos.rs"]
mod shows;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod shows;

pub fn desk() -> Desk {
    let mut way: Option<Sender<Errand>> = None;
    Box::new(move |errand, hears| {
        // A system shows no more of them once the window is closed, which is when they would be left there.
        if matches!(errand, Errand::Waits { .. }) || (way.is_none() && errand == Errand::Count(0)) {
            return;
        }
        let way = way.get_or_insert_with(|| {
            let (way, errands) = channel();
            let hears = hears.clone();
            let _ = thread::Builder::new().name("notices".into()).spawn(move || {
                run(&errands, &hears, &WAITS, || shows::Service::reach(&hears));
            });
            way
        });
        let _ = way.send(errand);
    })
}

/// What shows a notification on this system.
trait Shows {
    /// Nothing when it did not do it.
    fn run(&mut self, errand: &Errand) -> Option<()>;
}

/// What came of an errand.
#[derive(PartialEq)]
enum Came {
    Done,
    /// The service is there, and does not do this one.
    Refused,
    Nobody,
}

/// Until the window goes. The service is looked for again at each errand while there is none.
fn run<S: Shows>(errands: &Receiver<Errand>, hears: &Hears, waits: &[Duration], mut reach: impl FnMut() -> Option<S>) {
    let (mut service, mut left) = (None, waits.iter());
    let mut does = |errand: &Errand| {
        // One that went away since may have come back.
        let mut came = Came::Nobody;
        for _ in 0..2 {
            service = service.take().or_else(&mut reach);
            came = match service.as_mut().map(|there| there.run(errand)) {
                None => Came::Nobody,
                Some(None) => Came::Refused,
                Some(Some(())) => return Came::Done,
            };
            service = None;
        }
        came
    };
    while let Ok(errand) = errands.recv() {
        let errand = match errand {
            Errand::Show(notice) => Errand::Show(clean(notice)),
            Errand::Close(_) | Errand::Count(_) | Errand::Waits { .. } | Errand::Try => errand,
        };
        let mut came = does(&errand);
        while came == Came::Nobody
            && matches!(errand, Errand::Show(_))
            && let Some(wait) = left.next()
        {
            thread::sleep(*wait);
            came = does(&errand);
        }
        if came != Came::Nobody {
            // It is there, so one that goes away later is waited for as long as this one.
            left = waits.iter();
        }
        // One notice that is refused says nothing of the next.
        if came == Came::Nobody && matches!(errand, Errand::Show(_) | Errand::Try) {
            hears(Heard::Unable);
        }
    }
}

/// Without the signs that a service takes from nobody: they come from an agent, and one of them has all of it refused.
fn clean(notice: Notice) -> Notice {
    let plain = |text: String| {
        let is_plain = |sign: &char| match sign {
            '\n' | '\t' => true,
            '\u{fffe}' | '\u{ffff}' => false,
            _ => !sign.is_control(),
        };
        text.chars().filter(is_plain).collect()
    };
    Notice { title: plain(notice.title), body: plain(notice.body), ..notice }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{HOME, Shown};
    use std::{
        mem,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::Relaxed},
        },
    };

    /// Shows all but what has this title.
    struct Picky(Sender<Notice>);

    impl Shows for Picky {
        fn run(&mut self, errand: &Errand) -> Option<()> {
            let Errand::Show(notice) = errand else { return Some(()) };
            (notice.title != "Refused").then(|| self.0.send(notice.clone()).unwrap())
        }
    }

    fn notice(title: &str, body: &str) -> Errand {
        let [id, press] = ["one", "Open"].map(String::from);
        Errand::Show(Notice {
            id,
            title: title.into(),
            body: body.into(),
            press,
            to: (HOME, Shown::Nothing),
            machine: None,
        })
    }

    /// Has these done where the service comes at this look. Gives what was shown, and how often there was none.
    fn done(comes: usize, all: Vec<Errand>) -> (Vec<Notice>, usize) {
        let ((way, errands), (shows, shown), unable) = (channel(), channel(), Arc::new(AtomicUsize::new(0)));
        all.into_iter().for_each(|errand| way.send(errand).unwrap());
        drop(way);
        let (counts, mut looks) = (unable.clone(), 0);
        let hears: Hears = Arc::new(move |heard| {
            assert!(matches!(heard, Heard::Unable));
            counts.fetch_add(1, Relaxed);
        });
        run(&errands, &hears, &[Duration::ZERO; 3], || {
            looks += 1;
            (looks >= comes).then(|| Picky(shows.clone()))
        });
        drop(shows);
        (shown.iter().collect(), unable.load(Relaxed))
    }

    #[test]
    fn one_notice_that_fails_is_not_the_end_of_all() {
        let (shown, unable) = done(1, vec![notice("Refused", ""), notice("Next", "")]);
        assert_eq!((shown.len(), unable), (1, 0));
        // It came after the window.
        let (shown, unable) = done(6, vec![notice("First", "")]);
        assert_eq!((shown.len(), unable), (1, 0));
        assert_eq!(done(usize::MAX, vec![notice("First", "")]).1, 1, "nobody ever came");
        assert_eq!(done(usize::MAX, vec![Errand::Try]).1, 1, "who turns them on hears it at once");
    }

    /// Shows one, and is gone.
    struct Restarts(Sender<Notice>, bool);

    impl Shows for Restarts {
        fn run(&mut self, errand: &Errand) -> Option<()> {
            let Errand::Show(notice) = errand else { return None };
            (!mem::replace(&mut self.1, true)).then(|| self.0.send(notice.clone()).unwrap())
        }
    }

    #[test]
    fn a_service_that_restarts_each_day_is_waited_for_each_time() {
        let ((way, errands), (shows, shown)) = (channel(), channel());
        (0..9).for_each(|_| way.send(notice("Again", "")).unwrap());
        drop(way);
        let hears: Hears = Arc::new(|_| panic!("it came back every time"));
        let mut looks = 0;
        run(&errands, &hears, &[Duration::ZERO; 3], || {
            looks += 1;
            (looks % 4 == 0).then(|| Restarts(shows.clone(), false))
        });
        drop(shows);
        assert_eq!(shown.iter().count(), 9);
    }

    #[test]
    fn what_no_service_takes_is_left_out() {
        let (shown, _) = done(1, vec![notice("A\0 title\u{1b}", "Été\u{fffe}\u{ffff}\nand <b>")]);
        assert_eq!((&*shown[0].title, &*shown[0].body), ("A title", "Été\nand <b>"));
    }
}
