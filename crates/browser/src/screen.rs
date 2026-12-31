//! What a tab shows, as pictures for whoever watches it. Each has a session of their own, so that a phone on a slow
//! link is not sent what a desk is. Chrome draws only for them, and only when the page changed.

use crate::{
    program::SCALE,
    tab::{Page, Tab},
    wire::{Event, Session},
};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch},
    time::{Instant, sleep_until},
};

/// The time between a picture and the word that lets Chrome draw another, of which two are on their way at most:
/// some twenty a second. More would cost a processor for a page nobody touches.
const PACE: Duration = Duration::from_millis(100);
/// The same while a person acts in the page: what they do shows as soon as it is drawn.
const DRIVEN: Duration = Duration::from_millis(33);
const DRIVEN_FOR: Duration = Duration::from_secs(1);
/// Chrome drops what it draws while two pictures are on their way, the last of a movement too. Once it is over for as
/// long as this, the page is drawn again.
const RESTS: Duration = Duration::from_millis(200);
/// Nor does it always draw a page at rest that has another size or is another document: it is drawn again by then.
const TURNS: Duration = Duration::from_millis(300);
/// Nor does every start draw it: whoever has no picture by then starts again, later each time.
const STARTS: Duration = Duration::from_secs(1);
const TALLEST: u32 = 4320;
/// This many pictures within this time, while a person scrolls, are a movement. Its pictures are smaller and lighter, as
/// they come one after the other and nobody reads them.
const MOVES: usize = 4;
const MOVES_WITHIN: Duration = Duration::from_millis(300);
const MOVING_QUALITY: u32 = 50;
/// How often a page is drawn again for a picture at its full size, later each time.
const REDRAWS: u32 = 4;
/// A page in a panel is no wider: it scrolls as sharp as it rests.
const NARROW: u32 = 960;

pub struct Picture {
    pub jpeg: Vec<u8>,
    /// Of the page, in its own pixels.
    pub width: u32,
    pub height: u32,
    number: u64,
    at: Instant,
}

impl Picture {
    /// One that nobody waits for another after.
    pub(crate) fn still(jpeg: Vec<u8>, width: u32, height: u32) -> Self {
        Self { jpeg, width, height, number: 0, at: Instant::now() }
    }

    /// Whether it shows a page of that size. Chrome goes back to the size of its window when it shows another tab, and
    /// says the size that a page has as the picture leaves, which can have another shape than what is in it. Or the page
    /// is in it, shrunk into that window: such a picture is narrower than both `least`, what was asked, and the page
    /// at `scale`.
    fn is_of(&self, size: Option<(u32, u32)>, least: u32, scale: u32) -> bool {
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let is_whole = size_of(&self.jpeg).is_none_or(|(wide, high)| {
            let ratio = height / width;
            let least = f64::from(least).min(width * f64::from(scale)).min(f64::from(TALLEST) / ratio);
            // Each side of a smaller one is rounded, and one may follow from the other: a pixel of the height of a wide
            // page is several of its width.
            (f64::from(high) - f64::from(wide) * ratio).abs() <= 1.0 + ratio
                && f64::from(wide) + 1.0 + 1.0 / ratio >= least
        });
        is_whole && size.is_none_or(|size| size == (self.width, self.height))
    }
}

/// A session of its own on a tab, which stays awake for as long as somebody looks at it.
pub(crate) struct Look {
    pub tab: Arc<Tab>,
    pub session: Session,
    pub events: UnboundedReceiver<Event>,
}

pub struct Screen {
    look: Look,
    width: u32,
    /// The width asked for before, when it was smaller, until a picture has the new one.
    least: u32,
    /// How many pixels a picture has for one of the page. More than it has costs a few redraws.
    scale: u32,
    /// How often the page was drawn again since a picture had its full size.
    redraws: u32,
    quality: u32,
    last: Vec<u8>,
    on_their_way: Arc<AtomicU32>,
    /// When to draw the page again, for the end of a movement that nobody saw.
    again: Option<Instant>,
    /// How many starts drew nothing since the last picture, and when the last of them is given up.
    empty: u32,
    late: Option<Instant>,
    /// The last picture was not of the page at its size.
    is_off: bool,
    motion: Motion,
    changes: watch::Receiver<Page>,
    /// The document that is shown, and the size that was chosen for it.
    shows: (u64, Option<(u32, u32)>),
}

/// Whether a page moves because a person scrolls it, by when its pictures come.
#[derive(Default)]
struct Motion {
    recent: VecDeque<Instant>,
    is_on: bool,
}

impl Motion {
    /// One came `at`. Says whether the movement began or ended with it.
    fn comes(&mut self, at: Instant, scrolled: Option<Instant>) -> bool {
        let is_scrolled = |within| scrolled.is_some_and(|last| at.saturating_duration_since(last) < within);
        self.recent.push_back(at);
        self.recent.retain(|one| at.duration_since(*one) <= MOVES_WITHIN);
        let was_on = self.is_on;
        if was_on && !is_scrolled(RESTS) {
            *self = Self::default();
        } else if self.recent.len() >= MOVES && is_scrolled(MOVES_WITHIN) {
            self.is_on = true;
        }
        self.is_on != was_on
    }
}

impl Tab {
    pub(crate) async fn look(self: &Arc<Self>) -> Result<Look> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Attached {
            session_id: String,
        }
        // A view of the desktop app has one session for everybody.
        let session_id = if self.is_hosted {
            self.session.id.clone()
        } else {
            let asked = json!({ "targetId": self.id, "flatten": true });
            self.root.ask::<Attached>("Target.attachToTarget", asked).await?.session_id
        };
        let (session, events) = self.root.sibling(&session_id);
        self.watchers.fetch_add(1, Relaxed);
        let look = Look { tab: self.clone(), session, events };
        self.wake().await?;
        Ok(look)
    }

    /// Shows the tab as JPEG pictures no wider than `width`.
    pub async fn watch(self: &Arc<Self>, width: u32, quality: u32) -> Result<Screen> {
        let look = self.look().await?;
        let changes = self.changes();
        let shows = subject(&changes.borrow());
        let mut screen = Screen {
            look,
            width,
            least: width,
            scale: *SCALE,
            redraws: 0,
            quality,
            last: vec![],
            on_their_way: Arc::default(),
            again: None,
            empty: 0,
            late: None,
            is_off: false,
            motion: Motion::default(),
            changes,
            shows,
        };
        screen.start();
        Ok(screen)
    }

    /// Whether somebody is shown this tab, or is to answer it.
    pub fn is_watched(&self) -> bool {
        self.watchers.load(Relaxed) > 0 || self.page().asks.is_some()
    }
}

impl Screen {
    /// Chrome draws the page at once when it starts, even one that does not move.
    fn start(&mut self) {
        self.empty += 1;
        self.late = Some(Instant::now() + STARTS * self.empty);
        let (width, quality) = match self.motion.is_on {
            true => (moving_width(self.width), self.quality.min(MOVING_QUALITY)),
            false => (self.width, self.quality),
        };
        let session = self.look.session.clone();
        let asked = json!({ "format": "jpeg", "quality": quality, "maxWidth": width, "maxHeight": TALLEST });
        host::task::spawn(async move {
            drop(session.send("Page.stopScreencast", json!({})));
            session.insist("Page.startScreencast", asked).await
        });
    }

    /// The next picture that differs from the last, or `None` once the tab is gone. Chrome waits for it to be
    /// [taken](Self::taken).
    pub async fn next(&mut self) -> Option<Picture> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Frame<'a> {
            data: &'a str,
            metadata: Metadata,
            session_id: u64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Metadata {
            device_width: f64,
            device_height: f64,
        }
        loop {
            let again = self.again.into_iter().chain(self.late).min();
            let event = tokio::select! {
                event = self.look.events.recv() => event?,
                () = sleep_until(again.unwrap_or_else(Instant::now)), if again.is_some() => {
                    (self.again, self.is_off) = (None, false);
                    self.motion = Motion::default();
                    self.start();
                    continue;
                }
                Ok(()) = self.changes.changed() => {
                    let shows = subject(&self.changes.borrow_and_update());
                    if std::mem::replace(&mut self.shows, shows) != shows {
                        self.again = Some(Instant::now() + TURNS);
                    }
                    continue;
                }
            };
            let Ok(Frame { data, metadata, session_id }) = event.read() else { continue };
            (self.empty, self.late) = (0, None);
            let at = Instant::now();
            let jpeg = STANDARD.decode(data).unwrap_or_default();
            let (width, height) = (metadata.device_width as u32, metadata.device_height as u32);
            let picture = Picture { jpeg, width, height, number: session_id, at };
            let scrolled = *self.look.tab.scrolled.lock();
            if moving_width(self.width) < self.width && self.motion.comes(at, scrolled) {
                self.start();
            }
            if self.on_their_way.fetch_add(1, Relaxed) > 0 || self.motion.is_on {
                self.again = Some(at + RESTS);
            }
            let size = self.look.tab.page().size;
            let is_full = picture.is_of(size, self.width, self.scale);
            if is_full {
                (self.least, self.redraws) = (self.width, 0);
            }
            let is_shown = is_full || picture.is_of(size, moving_width(self.least), 1);
            let was_off = std::mem::replace(&mut self.is_off, !is_shown);
            if self.is_off {
                if !was_off {
                    self.look.tab.hold_size();
                }
                self.again.get_or_insert(at + TURNS);
            } else if !is_full && self.again.is_none() && self.redraws < REDRAWS {
                // One of a movement, or shrunk into a window that is not much smaller: it does until the next.
                self.redraws += 1;
                self.again = Some(at + TURNS * self.redraws);
            }
            if !self.is_off && picture.jpeg != self.last {
                self.last.clone_from(&picture.jpeg);
                return Some(picture);
            }
            self.taken(&picture);
        }
    }

    /// Lets Chrome draw another.
    pub fn taken(&self, picture: &Picture) {
        let (session, number, at) = (self.look.session.clone(), picture.number, picture.at);
        let (on_their_way, mut driven) = (self.on_their_way.clone(), self.look.tab.driven.subscribe());
        host::task::spawn(async move {
            let is_driven = driven.borrow_and_update().is_some_and(|last| last.elapsed() < DRIVEN_FOR);
            tokio::select! {
                () = sleep_until(at + if is_driven { DRIVEN } else { PACE }) => {}
                _ = driven.changed() => {}
            }
            on_their_way.fetch_sub(1, Relaxed);
            drop(session.send("Page.screencastFrameAck", json!({ "sessionId": number })));
        });
    }

    /// Has the page drawn as it is, though nothing moved.
    pub fn again(&mut self) {
        self.last.clear();
        self.start();
    }

    pub fn resize(&mut self, width: u32) {
        if self.width != width {
            self.least = self.least.min(width);
            self.width = width;
            self.again();
        }
    }
}

/// The width and the height of a JPEG, as its head says.
fn size_of(jpeg: &[u8]) -> Option<(u16, u16)> {
    let two = |at: usize| Some(u16::from_be_bytes(jpeg.get(at..at + 2)?.try_into().ok()?));
    let mut at = 2;
    loop {
        let marker = two(at).filter(|marker| *marker > 0xff00)?;
        if (0xffc0..=0xffc2).contains(&marker) {
            return Some((two(at + 7)?, two(at + 5)?));
        }
        at += 2 + usize::from(two(at + 2)?);
    }
}

/// What has to be drawn once it is another.
fn subject(page: &Page) -> (u64, Option<(u32, u32)>) {
    (page.document, page.size)
}

/// Half the width, but never narrower than a panel.
fn moving_width(width: u32) -> u32 {
    (width / 2).max(NARROW).min(width)
}

impl Drop for Look {
    fn drop(&mut self) {
        self.tab.watchers.fetch_sub(1, Relaxed);
        self.tab.uses.send_replace(Instant::now());
        if self.tab.is_hosted {
            drop(self.session.send("Page.stopScreencast", json!({})));
            return;
        }
        self.session.forget();
        drop(self.tab.root.send("Target.detachFromTarget", json!({ "sessionId": self.session.id })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use tokio::{sync::mpsc::unbounded_channel, time::timeout};

    /// Chrome shrinks the page into the window that it had, and says the size of the page.
    #[test]
    fn a_picture_smaller_than_what_was_asked_is_not_of_the_page() {
        let is_at = |(wide, high): (u16, u16), (width, height), least, scale| {
            let ([w, x], [h, y]) = (wide.to_be_bytes(), high.to_be_bytes());
            let jpeg = vec![0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, h, y, w, x, 3, 0];
            Picture::still(jpeg, width, height).is_of(Some((width, height)), least, scale)
        };
        let is_of = |drawn, page, least| is_at(drawn, page, least, 1);
        assert!(!is_of((111, 200), (780, 1400), 390));
        assert!(is_of((390, 700), (780, 1400), 390));
        // No wider than the page, on any screen, and no taller than any picture.
        assert!(is_of((780, 1400), (780, 1400), 1280) && is_of((1280, 2297), (780, 1400), 1280));
        assert!(is_of((216, 4320), (400, 8000), 390));
        // What Chrome draws of a page that is wide and low.
        assert!(is_of((947, 148), (1920, 300), 950) && !is_of((900, 141), (1920, 300), 950));
        // On a card a whole picture has twice the pixels of the page.
        assert!(is_at((1560, 2400), (780, 1200), 1560, 2) && !is_at((927, 1426), (780, 1200), 1560, 2));
    }

    /// Around a change of size, and once Chrome showed another tab.
    #[tokio::test]
    async fn a_picture_of_another_size_or_shape_is_not_shown_and_the_page_measures_again() {
        let (orders, mut ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", Some("frame".into()), None, unbounded_channel().0);
        tab.page.send_modify(|page| page.size = Some((984, 1458)));
        let mut screen = tab.watch(492, 70).await.unwrap();
        let drawn = |(wide, high): (u16, u16), (width, height)| {
            let ([w, x], [h, y]) = (wide.to_be_bytes(), high.to_be_bytes());
            let data = STANDARD.encode([0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8, h, y, w, x, 3, 0]);
            let metadata = json!({ "deviceWidth": width, "deviceHeight": height });
            let params = json!({ "data": data, "metadata": metadata, "sessionId": 1 });
            let event = json!({ "method": "Page.screencastFrame", "sessionId": "view", "params": params });
            root.hear(&event.to_string());
        };
        while ordered.try_recv().is_ok() {}
        // That of the window of Chrome, said to be of the page and then of the window.
        drawn((492, 274), (984, 1458));
        drawn((492, 274), (1280, 713));
        // Or the page shrunk into that window.
        drawn((185, 274), (984, 1458));
        assert!(timeout(Duration::from_millis(100), screen.next()).await.is_err());
        let ordered: Vec<_> = std::iter::from_fn(|| ordered.try_recv().ok()).collect();
        let sized: Vec<_> = ordered.iter().filter(|order| order.contains("setDeviceMetricsOverride")).collect();
        assert!(sized.len() == 1 && sized[0].contains(r#""height":1458"#), "{ordered:?}");
        drawn((492, 729), (984, 1458));
        let picture = timeout(Duration::from_secs(5), screen.next()).await.unwrap().unwrap();
        assert_eq!((picture.width, picture.height), (984, 1458));
    }

    /// It is shown, as those of a movement are, but a page at rest does not keep it.
    #[tokio::test]
    async fn a_picture_a_little_smaller_than_what_was_asked_is_drawn_again() {
        let (orders, mut ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", Some("frame".into()), None, unbounded_channel().0);
        let mut screen = tab.watch(600, 70).await.unwrap();
        let drawn = |(wide, high): (u16, u16)| {
            let ([w, x], [h, y]) = (wide.to_be_bytes(), high.to_be_bytes());
            let data = STANDARD.encode([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, h, y, w, x, 3, 0]);
            let metadata = json!({ "deviceWidth": 1920, "deviceHeight": 1080 });
            let params = json!({ "data": data, "metadata": metadata, "sessionId": 1 });
            root.hear(&json!({ "method": "Page.screencastFrame", "sessionId": "view", "params": params }).to_string());
        };
        let next = async |screen: &mut Screen| {
            let picture = timeout(Duration::from_secs(5), screen.next()).await.unwrap().unwrap();
            // As if it was taken at once: it is alone on its way.
            screen.on_their_way.store(0, Relaxed);
            size_of(&picture.jpeg).unwrap().0
        };
        drawn((600, 338));
        assert!(next(&mut screen).await == 600 && screen.again.is_none());
        // One was on its way when whoever looks at it made it wider.
        screen.resize(1920);
        drawn((600, 338));
        assert_eq!(next(&mut screen).await, 600);
        drawn((1920, 1080));
        assert_eq!(next(&mut screen).await, 1920);
        screen.again = None;
        while ordered.try_recv().is_ok() {}
        drawn((1268, 713));
        assert!(next(&mut screen).await == 1268 && screen.again.is_some());
        // The window can be as small once it is drawn again. It is not for ever, should no picture be larger.
        for redraws in 2..=REDRAWS + 1 {
            screen.again = None;
            drawn((1268, 713));
            assert!(timeout(Duration::from_millis(50), screen.next()).await.is_err(), "it is the same");
            screen.on_their_way.store(0, Relaxed);
            assert_eq!(screen.again.is_some(), redraws <= REDRAWS);
        }
        drawn((600, 338));
        let starts = async { while !ordered.recv().await.unwrap().contains("startScreencast") {} };
        let both = async {
            tokio::select! { _ = screen.next() => panic!("it is too small"), () = starts => {} }
        };
        timeout(Duration::from_secs(5), both).await.unwrap();
    }

    /// Or whoever looks at it would keep the light picture of a page that moved.
    #[tokio::test]
    async fn a_start_that_draws_nothing_is_started_again() {
        let (orders, mut ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", Some("frame".into()), None, unbounded_channel().0);
        let mut screen = tab.watch(492, 70).await.unwrap();
        let drawn = json!({ "data": "", "metadata": { "deviceWidth": 1280, "deviceHeight": 800 }, "sessionId": 1 });
        let twice = async {
            for _ in 0..2 {
                while !ordered.recv().await.unwrap().contains("startScreencast") {}
            }
            root.hear(&json!({ "method": "Page.screencastFrame", "sessionId": "view", "params": drawn }).to_string());
        };
        screen.last.push(0);
        let (picture, ()) =
            timeout(Duration::from_secs(5), async { tokio::join!(screen.next(), twice) }).await.unwrap();
        assert_eq!(picture.unwrap().width, 1280);
        assert!(screen.again.is_none() && screen.late.is_none(), "it rests");
    }

    #[test]
    fn a_page_moves_while_it_is_scrolled_and_its_pictures_follow_each_other() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        // When its pictures come, when it was scrolled last, and which of them it moves after.
        let cases: [(&[u64], Option<u64>, &[bool]); 5] = [
            (&[0, 50, 100, 150], Some(0), &[false, false, false, true]),
            // Nobody scrolls: it is a film.
            (&[0, 50, 100, 150], None, &[false; 4]),
            // A machine that is slow to draw gives none that is worth it.
            (&[0, 200, 400, 600], Some(600), &[false; 4]),
            // It was scrolled too long ago for one that began just now, and then for one that went on.
            (&[400, 450, 500, 550], Some(0), &[false; 4]),
            (&[0, 50, 100, 150, 199, 200], Some(0), &[false, false, false, true, true, false]),
        ];
        for (come, scrolled, expected) in cases {
            let mut motion = Motion::default();
            let mut was_on = false;
            for (ms, is_on) in come.iter().zip(expected) {
                assert_eq!(motion.comes(at(*ms), scrolled.map(at)), was_on != *is_on, "{come:?} at {ms}");
                assert_eq!(motion.is_on, *is_on, "{come:?} at {ms}");
                was_on = *is_on;
            }
        }
    }
}
