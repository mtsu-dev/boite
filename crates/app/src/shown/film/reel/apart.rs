//! A film that is read on a thread of its own, by something that waits as long as it likes. When it says nothing it is
//! left there, and another one goes on from the same place: what a system decodes with may stop for good. So it does
//! when a film that was read until there cannot be read any more: that may be taken away, as when a computer sleeps.

use super::{Frame, Head, Reel, SLOW};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

#[derive(Clone, Copy)]
enum Ask {
    Next,
    To(f64),
}

type Told = Result<Option<Frame>, String>;
type Open<R> = dyn Fn() -> Result<(Head, R), String> + Send + Sync;
type Begun = Result<(Head, Sender<Ask>, Receiver<Told>), String>;

pub struct Apart<R> {
    open: Arc<Open<R>>,
    /// How long the one that reads may say nothing, and the one after it.
    patience: [Duration; 2],
    asks: Sender<Ask>,
    told: Receiver<Told>,
    /// The second it is at, and whether the picture of that second was given.
    at: (f64, bool),
    /// Why it gives nothing more.
    lost: Option<String>,
}

fn slow<T>() -> Result<T, String> {
    Err(SLOW.into())
}

/// Opens it on a thread, where it stays. Gives nothing when that one says nothing.
fn begins<R: Reel + 'static>(open: &Arc<Open<R>>, patience: Duration) -> Option<Begun> {
    let (asks, asked) = channel();
    let (tells, told) = channel();
    let (opens, opened) = channel();
    let open = open.clone();
    let reads = move || match open() {
        Ok((head, mut reel)) => {
            let _ = opens.send(Ok(head));
            for ask in asked {
                let told = match ask {
                    Ask::Next => reel.next(),
                    Ask::To(second) => reel.to(second).map(|()| None),
                };
                if tells.send(told).is_err() {
                    break;
                }
            }
        }
        Err(why) => {
            let _ = opens.send(Err(why));
        }
    };
    if let Err(why) = thread::Builder::new().name("film".into()).spawn(reads) {
        return Some(Err(why.to_string()));
    }
    let head: Result<Head, String> = opened.recv_timeout(patience).ok()?;
    Some(head.map(|head| (head, asks, told)))
}

impl<R: Reel + 'static> Apart<R> {
    pub fn open(
        open: impl Fn() -> Result<(Head, R), String> + Send + Sync + 'static,
        patience: [Duration; 2],
    ) -> Result<(Head, Self), String> {
        let open: Arc<Open<R>> = Arc::new(open);
        let begun = patience.iter().find_map(|patience| begins(&open, *patience));
        let (head, asks, told) = begun.unwrap_or_else(slow)?;
        Ok((head, Self { open, patience, asks, told, at: (0.0, false), lost: None }))
    }

    /// What it says, or nothing when it says nothing.
    fn told(&self, ask: Ask, patience: Duration) -> Option<Told> {
        // One that is gone answers no more, which is seen at once.
        let _ = self.asks.send(ask);
        self.told.recv_timeout(patience).ok()
    }

    fn ask(&mut self, ask: Ask) -> Told {
        if let Some(why) = &self.lost {
            return Err(why.clone());
        }
        let told = match self.told(ask, self.patience[0]) {
            Some(Ok(told)) => Ok(told),
            Some(Err(_)) | None => self.again(ask),
        };
        if let Err(why) = &told {
            self.lost = Some(why.clone());
        }
        told
    }

    /// Has another one read it, from where this one stopped.
    fn again(&mut self, ask: Ask) -> Told {
        let patience = self.patience[1];
        (_, self.asks, self.told) = begins(&self.open, patience).unwrap_or_else(slow)?;
        self.patience[0] = patience;
        let (at, is_given) = self.at;
        if matches!(ask, Ask::Next) {
            self.told(Ask::To(at), patience).unwrap_or_else(slow)?;
        }
        // The first one there is the last that was given.
        let is_old = |frame: &Frame| is_given && matches!(ask, Ask::Next) && frame.at <= at;
        loop {
            let told = self.told(ask, patience).unwrap_or_else(slow)?;
            if !told.as_ref().is_some_and(is_old) {
                return Ok(told);
            }
        }
    }
}

impl<R: Reel + 'static> Reel for Apart<R> {
    fn next(&mut self) -> Told {
        let told = self.ask(Ask::Next)?;
        if let Some(frame) = &told {
            self.at = (frame.at, true);
        }
        Ok(told)
    }

    fn to(&mut self, second: f64) -> Result<(), String> {
        self.ask(Ask::To(second))?;
        self.at = (second, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    const GONE: &str = "Cannot Decode";

    /// Ten pictures, one a second. The first `stops` that are opened give nothing more after so many answers.
    struct Counts {
        next: usize,
        answers: Option<usize>,
        /// Whether it then says so.
        fails: bool,
    }

    impl Counts {
        fn answer(&mut self) -> Result<(), String> {
            match &mut self.answers {
                Some(0) if self.fails => return Err(GONE.into()),
                Some(0) => loop {
                    thread::park();
                },
                Some(left) => *left -= 1,
                None => {}
            }
            Ok(())
        }
    }

    impl Reel for Counts {
        fn next(&mut self) -> Told {
            self.answer()?;
            let at = self.next as f64;
            self.next += 1;
            Ok((at < 10.0).then(|| Frame { at, size: [1, 1], rgba: vec![0; 4] }))
        }

        fn to(&mut self, second: f64) -> Result<(), String> {
            self.answer()?;
            self.next = second as usize;
            Ok(())
        }
    }

    fn film(stops: usize, answers: usize, fails: bool) -> Apart<Counts> {
        let opened = AtomicUsize::new(0);
        let open = move || {
            let answers = (opened.fetch_add(1, Relaxed) < stops).then_some(answers);
            Ok((Head { size: [1, 1], seconds: 10.0 }, Counts { next: 0, answers, fails }))
        };
        Apart::open(open, [Duration::from_millis(50), Duration::from_secs(5)]).unwrap().1
    }

    fn rest(film: &mut Apart<Counts>) -> Vec<usize> {
        std::iter::from_fn(|| film.next().unwrap()).map(|frame| frame.at as usize).collect()
    }

    #[test]
    fn a_film_whose_reader_stops_goes_on_from_the_same_picture() {
        for (answers, fails) in (0..12).flat_map(|answers| [(answers, false), (answers, true)]) {
            assert_eq!(rest(&mut film(1, answers, fails)), (0..10).collect::<Vec<_>>(), "after {answers}, {fails}");
        }
    }

    #[test]
    fn a_film_whose_reader_stops_goes_where_it_was_to_go() {
        // It stops as it goes there, then before and after its first picture.
        for (answers, fails) in (2..5).flat_map(|answers| [(answers, false), (answers, true)]) {
            let mut film = film(1, answers, fails);
            film.next().unwrap();
            film.next().unwrap();
            film.to(6.5).unwrap();
            assert_eq!(rest(&mut film), [6, 7, 8, 9], "after {answers}, {fails}");
        }
    }

    #[test]
    fn the_reader_that_goes_on_may_be_slower_than_the_first_one() {
        struct Late(Counts);
        impl Reel for Late {
            fn next(&mut self) -> Told {
                thread::sleep(Duration::from_millis(80));
                self.0.next()
            }

            fn to(&mut self, second: f64) -> Result<(), String> {
                self.0.to(second)
            }
        }
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = opened.clone();
        let open = move || {
            counted.fetch_add(1, Relaxed);
            Ok((Head { size: [1, 1], seconds: 10.0 }, Late(Counts { next: 0, answers: None, fails: false })))
        };
        let mut film = Apart::open(open, [Duration::from_millis(50), Duration::from_secs(5)]).unwrap().1;
        while film.next().unwrap().is_some() {}
        assert_eq!(opened.load(Relaxed), 2);
    }

    #[test]
    fn a_film_that_no_reader_reads_says_so() {
        for (fails, why) in [(false, SLOW), (true, GONE)] {
            let mut film = film(usize::MAX, 1, fails);
            // One that says so is not waited for: a busy computer may let it say so late.
            film.patience[1] = Duration::from_millis(if fails { 5000 } else { 50 });
            film.next().unwrap();
            assert_eq!(film.next().map(|_| ()), Err(why.into()));
            assert_eq!(film.to(1.0), Err(why.into()));
        }
    }
}
