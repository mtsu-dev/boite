//! What reads a sound for the speakers, on a thread of its own. `browser/player.rs` hands it to the browser.

use super::{Heard, Out, Reading, SILENT, Shared, UNREAD, begins, loud, stretch};
use crate::{shown::Which, tasks, texts::Text};
use egui::Context;
use std::{
    fs,
    io::Cursor,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
};
use symphonia::core::io::MediaSource;
use web_time::{Duration, Instant};

/// How far ahead the speakers are kept, in seconds.
const AHEAD: f64 = 0.4;
const PACE: Duration = Duration::from_millis(60);
/// A way out that goes sooner than this did not work at all.
pub(super) const BRIEF: Duration = Duration::from_secs(1);

/// The one sound of the window. It is over when this goes.
pub struct Player {
    pub of: Which,
    number: u64,
    asks: Sender<Ask>,
    at: Shared,
}

pub(super) enum Ask {
    Turn,
    To(f64),
}

impl Player {
    /// Has it heard from this second on.
    pub fn new(ctx: &Context, of: Which, bytes: Vec<u8>, from: f64) -> Self {
        Self::begin(ctx, of, move || Some(Box::new(Cursor::new(bytes))), from)
    }

    /// The same for the sound of a film.
    pub fn film(ctx: &Context, of: Which, path: PathBuf, from: f64) -> Self {
        Self::begin(ctx, of, move || Some(Box::new(fs::File::open(path).ok()?)), from)
    }

    fn begin(
        ctx: &Context,
        of: Which,
        source: impl FnOnce() -> Option<Box<dyn MediaSource>> + Send + 'static,
        from: f64,
    ) -> Self {
        let (asks, asked) = channel();
        let ((number, at), volume, ctx) = (begins(ctx, of, from), loud::volume(ctx), ctx.clone());
        let here = at.clone();
        let plays = move || {
            let mut open = || Out::open().inspect(|out| out.ahead.lock().volume = volume.clone());
            let told = whole(|| hear(source().ok_or(UNREAD)?, from, &asked, (&at, number), &mut open));
            let mut now = at.lock();
            // Another one may have begun.
            if now.number == number {
                (now.is_on, now.trouble) = (false, told.err());
            }
            drop(now);
            ctx.request_repaint();
        };
        if tasks::apart("sound", plays).is_err() {
            let mut now = here.lock();
            (now.is_on, now.trouble) = (false, Some(SILENT));
        }
        Self { of, number, asks, at: here }
    }

    /// Whether it still listens: it does not once its sound could not be read, or another one began.
    pub fn turn(&self) -> bool {
        self.asks(Ask::Turn)
    }

    pub fn to(&self, second: f64) -> bool {
        self.asks(Ask::To(second))
    }

    fn asks(&self, ask: Ask) -> bool {
        self.at.lock().number == self.number && self.asks.send(ask).is_ok()
    }

    /// Where it is now. The speakers say so some times a second, and time goes on between two.
    pub fn heard(&self) -> Heard {
        let now = *self.at.lock();
        if now.number != self.number {
            Heard::Other
        } else if now.is_on {
            Heard::Here(now.told.map(|told| now.second + told.elapsed().min(PACE * 2).as_secs_f64()))
        } else {
            Heard::Over { is_none: now.trouble.is_some_and(|trouble| trouble.0 == UNREAD.0) }
        }
    }
}

/// What reads a sound may fail on one that is made wrong: the button says so, and does not stay on.
pub(super) fn whole(hears: impl FnOnce() -> Result<(), Text>) -> Result<(), Text> {
    catch_unwind(AssertUnwindSafe(hears)).unwrap_or(Err(UNREAD))
}

/// Plays it until its player goes or is no longer the one that is heard, or says why it does not.
pub(super) fn hear(
    source: Box<dyn MediaSource>,
    from: f64,
    asked: &Receiver<Ask>,
    (at, number): (&Shared, u64),
    open: &mut dyn FnMut() -> Option<Out>,
) -> Result<(), Text> {
    let mut reading = Reading::from(source).ok_or(UNREAD)?;
    if from > 0.0 {
        reading.to(from);
    }
    let mut out = Some(open().ok_or(SILENT)?);
    // Another one may begin at any time, and says from then on where it is itself.
    let own = || Some(at.lock()).filter(|now| now.number == number);
    if let Some(mut now) = own() {
        now.lasts = reading.lasts;
    }
    // Where the sound was when the speakers had taken nothing yet.
    let (mut start, mut over, mut step) = (from, false, 0.0);
    loop {
        // One is heard at a time.
        if own().is_none() {
            return Ok(());
        }
        if let Some(out) = &mut out {
            out.pass();
            let mut ahead = out.ahead.lock();
            while !over && ahead.samples.len() < (AHEAD * out.rate) as usize {
                match reading.next() {
                    Some((rate, piece)) => stretch(&piece, f64::from(rate) / out.rate, &mut step, &mut ahead.samples),
                    None => over = true,
                }
            }
            let Some(mut now) = own() else { return Ok(()) };
            now.second = start + ahead.taken as f64 / out.rate;
            now.told = (ahead.taken > 0).then(Instant::now);
            now.lasts = now.lasts.max(now.second);
            if over && ahead.samples.is_empty() {
                (now.is_on, now.second) = (false, 0.0);
            }
        }
        if let Some(gone) = out.take_if(|out| out.is_lost()) {
            // The person took their headset off: it goes on where it was, on the device that is there now.
            if gone.opened.elapsed() < BRIEF {
                return Err(SILENT);
            }
            (start, over) = (at.lock().second, false);
            reading.to(start);
            out = Some(open().ok_or(SILENT)?);
        }
        let ended = !at.lock().is_on;
        if ended && out.take().is_some() {
            (start, over) = (0.0, false);
            reading.to(0.0);
        }
        let wait = if out.is_some() { PACE } else { Duration::from_secs(3600) };
        match asked.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Ask::Turn) if out.is_some() => {
                // What was read ahead is read again.
                start = at.lock().second;
                out = None;
                over = false;
                reading.to(start);
                own().into_iter().for_each(|mut now| now.is_on = false);
            }
            Ok(ask) => {
                if let Ask::To(second) = ask {
                    (start, over) = (second, false);
                    reading.to(second);
                }
                out = Some(open().ok_or(SILENT)?);
                let Some(mut now) = own() else { return Ok(()) };
                (now.is_on, now.second) = (true, start);
            }
        }
    }
}
