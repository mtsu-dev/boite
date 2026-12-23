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

pub struct Picture {
    pub jpeg: Vec<u8>,
    /// Of the page, in its own pixels.
    pub width: u32,
    pub height: u32,
    number: u64,
    at: Instant,
}

pub struct Screen {
    tab: Arc<Tab>,
    session: Session,
    events: UnboundedReceiver<Event>,
    width: u32,
    quality: u32,
    last: Vec<u8>,
    on_their_way: Arc<AtomicU32>,
    /// When to draw the page again, for the end of a movement that nobody saw.
    again: Option<Instant>,
}

impl Tab {
    /// Shows the tab as JPEG pictures no wider than `width`.
    pub async fn watch(self: &Arc<Self>, width: u32, quality: u32) -> Result<Screen> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Attached {
            session_id: String,
        }
        let asked = json!({ "targetId": self.id, "flatten": true });
        let Attached { session_id } = self.root.ask("Target.attachToTarget", asked).await?;
        let (session, events) = self.root.sibling(&session_id);
        self.watchers.fetch_add(1, Relaxed);
        let screen = Screen {
            tab: self.clone(),
            session,
            events,
            width,
            quality,
            last: vec![],
            on_their_way: Arc::default(),
            again: None,
        };
        self.wake().await?;
        screen.start();
        Ok(screen)
    }

    /// Whether somebody is shown this tab.
    pub fn is_watched(&self) -> bool {
        self.watchers.load(Relaxed) > 0
    }
}

impl Screen {
    /// Chrome draws the page at once when it starts, even one that does not move.
    fn start(&self) {
        let (width, quality) = (self.width, self.quality);
        let session = self.session.clone();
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
                None => self.events.recv().await?,
                Some(again) => match timeout_at(again, self.events.recv()).await {
                    Ok(event) => event?,
                    Err(_) => {
                        self.again = None;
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
            if self.on_their_way.fetch_add(1, Relaxed) > 0 {
                self.again = Some(at + RESTS);
            }
            if picture.jpeg != self.last {
                self.last.clone_from(&picture.jpeg);
                return Some(picture);
            }
            self.taken(&picture);
        }
    }

    /// Lets Chrome draw another.
    pub fn taken(&self, picture: &Picture) {
        let (session, number, at) = (self.session.clone(), picture.number, picture.at);
        let (on_their_way, mut driven) = (self.on_their_way.clone(), self.tab.driven.subscribe());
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

    pub fn resize(&mut self, width: u32) {
        if self.width != width {
            self.width = width;
            self.last.clear();
            self.start();
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.tab.watchers.fetch_sub(1, Relaxed);
        self.tab.uses.send_replace(Instant::now());
        self.session.forget();
        drop(self.tab.root.send("Target.detachFromTarget", json!({ "sessionId": self.session.id })));
    }
}
