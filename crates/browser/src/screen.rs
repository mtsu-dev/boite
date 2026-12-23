//! What a tab shows, as pictures for whoever watches it. Each has a session of their own, so that a phone on a slow
//! link is not sent what a desk is. Chrome draws only for them, and only when the page changed.

use crate::{
    tab::Tab,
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
    sync::mpsc::UnboundedReceiver,
    time::{Instant, sleep_until, timeout_at},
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
const TALLEST: u32 = 4320;
/// This many pictures within this time, while a person scrolls, are a movement. Its pictures are smaller and lighter, as
/// they come one after the other and nobody reads them.
const MOVES: usize = 4;
const MOVES_WITHIN: Duration = Duration::from_millis(300);
const MOVING_QUALITY: u32 = 50;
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
    quality: u32,
    last: Vec<u8>,
    on_their_way: Arc<AtomicU32>,
    /// When to draw the page again, for the end of a movement that nobody saw.
    again: Option<Instant>,
    recent: VecDeque<Instant>,
    is_moving: bool,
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
        let screen = Screen {
            look,
            width,
            quality,
            last: vec![],
            on_their_way: Arc::default(),
            again: None,
            recent: VecDeque::new(),
            is_moving: false,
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
    fn start(&self) {
        let (width, quality) = match self.is_moving {
            true => (moving_width(self.width), self.quality.min(MOVING_QUALITY)),
            false => (self.width, self.quality),
        };
        let session = self.look.session.clone();
        let asked = json!({ "format": "jpeg", "quality": quality, "maxWidth": width, "maxHeight": TALLEST });
        tokio::spawn(async move {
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
            let event = match self.again {
                None => self.look.events.recv().await?,
                Some(again) => match timeout_at(again, self.look.events.recv()).await {
                    Ok(event) => event?,
                    Err(_) => {
                        self.again = None;
                        self.rests();
                        self.start();
                        continue;
                    }
                },
            };
            let Ok(Frame { data, metadata, session_id }) = event.read() else { continue };
            let at = Instant::now();
            let jpeg = STANDARD.decode(data).unwrap_or_default();
            let (width, height) = (metadata.device_width as u32, metadata.device_height as u32);
            let picture = Picture { jpeg, width, height, number: session_id, at };
            self.moves(at);
            if self.on_their_way.fetch_add(1, Relaxed) > 0 || self.is_moving {
                self.again = Some(at + RESTS);
            }
            if picture.jpeg != self.last {
                self.last.clone_from(&picture.jpeg);
                return Some(picture);
            }
            self.taken(&picture);
        }
    }

    /// Has the pictures be of the size that fits what the page does, as one came `at`.
    fn moves(&mut self, at: Instant) {
        let scrolled = *self.look.tab.scrolled.lock();
        let is_scrolled = |within| scrolled.is_some_and(|last| at.saturating_duration_since(last) < within);
        self.recent.push_back(at);
        self.recent.retain(|one| at.duration_since(*one) <= MOVES_WITHIN);
        if self.is_moving && !is_scrolled(RESTS) {
            self.rests();
            self.start();
        } else if !self.is_moving
            && self.recent.len() >= MOVES
            && is_scrolled(MOVES_WITHIN)
            && moving_width(self.width) < self.width
        {
            self.is_moving = true;
            self.start();
        }
    }

    fn rests(&mut self) {
        self.is_moving = false;
        self.recent.clear();
    }

    /// Lets Chrome draw another.
    pub fn taken(&self, picture: &Picture) {
        let (session, number, at) = (self.look.session.clone(), picture.number, picture.at);
        let (on_their_way, mut driven) = (self.on_their_way.clone(), self.look.tab.driven.subscribe());
        tokio::spawn(async move {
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
            self.width = width;
            self.again();
        }
    }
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
