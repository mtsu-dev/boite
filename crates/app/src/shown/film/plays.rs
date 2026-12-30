//! The thread of a film that is open: it reads a few pictures ahead of the one that shows, and waits.
//! `browser/film.rs` has the browser do so.

use super::reel::{Head, Reel, open};
use crate::tasks;
use egui::{ColorImage, Context, Rect, TextureId, Ui, mutex::Mutex};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
};

/// So many pictures wait to be shown: each is as heavy as its place is large.
const AHEAD: usize = 3;
/// What is due so soon is due.
const SOON: f64 = 0.004;

enum Ask {
    /// There is room for more pictures.
    More,
    /// To this second, which is the nth place that is gone to.
    To(f64, u64),
    /// Pictures this large, from this second on.
    Side(u32, f64, u64),
}

#[derive(Default)]
struct Now {
    head: Option<Head>,
    ahead: VecDeque<(f64, ColorImage)>,
    /// How many places were gone to: what was read for one before is dropped.
    place: u64,
    /// The window waits for a picture.
    waits: bool,
    /// Nothing comes after those that are there.
    is_over: bool,
    /// Why nothing can be read.
    why: Option<String>,
}

type Opened = Result<(Head, Box<dyn Reel>), String>;

/// A film that is open. Its thread ends as this goes.
pub struct Plays {
    asks: Sender<Ask>,
    now: Arc<Mutex<Now>>,
    /// No picture was shown since it went there.
    is_fresh: bool,
}

/// What there is to show now.
#[derive(Default)]
pub struct Due {
    pub image: Option<ColorImage>,
    /// The second of the one after it.
    pub next: Option<f64>,
    pub is_over: bool,
    /// The window is behind by so much, and nothing nearer is read yet.
    pub late: f64,
}

impl Plays {
    /// Opens it, with pictures whose longer side is `most` at the most.
    pub fn new(ctx: &Context, path: PathBuf, most: u32, from: f64) -> Self {
        Self::of(ctx, move |most| open(&path, most), most, from)
    }

    fn of(ctx: &Context, open: impl Fn(u32) -> Opened + Send + 'static, most: u32, from: f64) -> Self {
        let (asks, asked) = channel();
        let now = Arc::new(Mutex::new(Now { waits: true, ..Now::default() }));
        let (shared, ctx) = (now.clone(), ctx.clone());
        let films = move || {
            let reads = AssertUnwindSafe(|| run(&open, most, from, &asked, &shared, &ctx));
            // What reads a film may fail on one that is made wrong.
            let told = catch_unwind(reads).unwrap_or_else(|_| Err("It is made wrong.".into()));
            if let Err(why) = told {
                let mut now = shared.lock();
                (now.why, now.is_over) = (Some(why), true);
                drop(now);
                ctx.request_repaint();
            }
        };
        if let Err(why) = tasks::apart("film", films) {
            now.lock().why = Some(why.to_string());
        }
        Self { asks, now, is_fresh: true }
    }

    pub fn head(&self) -> Option<Head> {
        self.now.lock().head
    }

    /// Why it cannot be read.
    pub fn why(&self) -> Option<String> {
        self.now.lock().why.clone()
    }

    /// Its file stays as long as it is open.
    pub const fn is_lost(&self) -> bool {
        false
    }

    /// Each picture is given to its texture as it is due.
    pub const fn fills(&self, _: &Ui, _: Rect, _: TextureId) {}

    pub fn to(&mut self, second: f64) {
        let place = self.leaves();
        let _ = self.asks.send(Ask::To(second, place));
    }

    pub fn side(&mut self, most: u32, second: f64) {
        let place = self.leaves();
        let _ = self.asks.send(Ask::Side(most, second, place));
    }

    fn leaves(&mut self) -> u64 {
        self.is_fresh = true;
        let mut now = self.now.lock();
        now.place += 1;
        now.ahead.clear();
        (now.is_over, now.waits) = (false, true);
        now.place
    }

    /// The picture of this second, if it is another than the one that shows.
    pub fn due(&mut self, second: f64) -> Due {
        let mut now = self.now.lock();
        let mut due = Due::default();
        let mut last = None;
        while now.ahead.front().is_some_and(|(at, _)| self.is_fresh || *at <= second + SOON) {
            self.is_fresh = false;
            (last, due.image) = now.ahead.pop_front().unzip();
        }
        due.next = now.ahead.front().map(|(at, _)| *at);
        due.is_over = now.is_over && now.ahead.is_empty();
        if now.ahead.is_empty() && !now.is_over {
            now.waits = true;
            due.late = last.map_or(0.0, |last| second - last);
        }
        drop(now);
        if due.image.is_some() {
            let _ = self.asks.send(Ask::More);
        }
        due
    }
}

fn run(
    open: &impl Fn(u32) -> Opened,
    mut most: u32,
    from: f64,
    asked: &Receiver<Ask>,
    shared: &Mutex<Now>,
    ctx: &Context,
) -> Result<(), String> {
    let (head, mut reel) = open(most)?;
    shared.lock().head = Some(head);
    let (mut place, mut goes, mut began) = (0, (from > 0.0).then_some(from), false);
    let mut is_first = goes.is_none();
    loop {
        // Of all that was asked, only the last place is gone to: a hand on the line asks for many.
        loop {
            let full = {
                let now = shared.lock();
                now.is_over || now.ahead.len() >= AHEAD
            };
            let ask = if full { asked.recv().map_err(|_| TryRecvError::Disconnected) } else { asked.try_recv() };
            match ask {
                Ok(Ask::More) => {}
                Ok(Ask::To(second, nth)) => (goes, place) = (Some(second), nth),
                Ok(Ask::Side(side, second, nth)) => {
                    // The one before is closed first: a system may open so many.
                    drop(reel);
                    reel = open(side)?.1;
                    (most, goes, place) = (side, Some(second), nth);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        let went = goes.take().map_or(Ok(()), |second| reel.to(second));
        let image = match went.and_then(|()| reel.next()) {
            Ok(frame) => frame.map(|frame| (frame.at, ColorImage::from_rgba_premultiplied(frame.size, &frame.rgba))),
            Err(why) if !began => return Err(why),
            // One that breaks off after some pictures ends there. What failed may give nothing more, and it has others.
            Err(_) => {
                drop(reel);
                reel = open(most)?.1;
                None
            }
        };
        if image.is_none() && !began {
            // There is nothing where it was left: it begins again, if there is a picture at all.
            if std::mem::replace(&mut is_first, true) {
                return Err("There is no picture in it.".into());
            }
            goes = Some(0.0);
            continue;
        }
        began |= image.is_some();
        let mut now = shared.lock();
        if now.place != place {
            continue;
        }
        match image {
            Some(image) => now.ahead.push_back(image),
            None => now.is_over = true,
        }
        if std::mem::take(&mut now.waits) {
            drop(now);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shown::film::reel::Frame;
    use std::{
        thread,
        time::{Duration, Instant},
    };

    /// A film of two seconds, of which nothing can be read past the first one, and nothing at all after that.
    struct Made(f64, bool);

    impl Reel for Made {
        fn next(&mut self) -> Result<Option<Frame>, String> {
            self.to(self.0 + 0.5)?;
            Ok(Some(Frame { at: self.0 - 0.5, size: [1, 1], rgba: vec![255; 4] }))
        }

        fn to(&mut self, second: f64) -> Result<(), String> {
            (self.0, self.1) = (second, self.1 || second > 1.0);
            if self.1 { Err("It breaks off.".into()) } else { Ok(()) }
        }
    }

    #[test]
    fn a_place_that_cannot_be_read_is_an_end_and_the_others_stay() {
        let head = Head { size: [1, 1], seconds: 2.0 };
        let mut plays = Plays::of(&Context::default(), move |_| Ok((head, Box::new(Made(0.0, false)))), 1, 0.0);
        let mut shows = |to: Option<f64>, second: f64| {
            to.into_iter().for_each(|second| plays.to(second));
            let since = Instant::now();
            loop {
                if let Some(why) = plays.why() {
                    return Err(why);
                }
                let due = plays.due(second);
                if due.image.is_some() || due.is_over {
                    return Ok(due.image.is_some());
                }
                assert!(since.elapsed() < Duration::from_secs(20), "nothing came");
                thread::yield_now();
            }
        };
        assert_eq!(shows(None, 0.0), Ok(true));
        assert_eq!(shows(Some(1.5), 1.5), Ok(false), "it ends there");
        assert_eq!(shows(Some(0.5), 0.5), Ok(true), "and is still seen elsewhere");
    }
}
