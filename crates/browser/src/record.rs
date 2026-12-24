//! A tab filmed as an MP4 with no sound. Another page of the same Chrome, which nobody sees, encodes the pictures
//! (`record.js`) and holds the video until it is read.

use crate::{Chrome, kit::Evaluated, screen::Look, tab::Tab, wire::Session};
use anyhow::{Context, Result, bail};
use api::browser::{Codec, Ending, RECORDING_MAX, Recording};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    future::{Future, pending},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::watch,
    task::AbortHandle,
    time::{Instant, sleep_until},
};

const SCRIPT: &str = include_str!("record.js");
/// A little less than the time between two pictures, so that one that comes in time is never held back.
const EARLY: Duration = Duration::from_millis(4);
/// Chrome draws nothing while this many pictures wait for their word.
const WAITING: usize = 2;
/// What it drew meanwhile is lost, the end of a movement too: the page is drawn again when no picture comes for so long.
const RESTS: Duration = Duration::from_millis(150);

/// What becomes of a tab that is filmed.
#[derive(Clone)]
enum Film {
    Runs,
    Over(Recording),
    /// The page showed what no picture may show.
    Withheld,
    Lost(String),
}

pub struct Take {
    room: Arc<Room>,
    film: watch::Receiver<Film>,
    filming: AbortHandle,
}

/// The page that encodes, alone in what shares no cookie with any other.
struct Room {
    session: Session,
    root: Session,
    context: String,
}

impl Room {
    async fn call<T: DeserializeOwned>(&self, call: &str, args: &[Value]) -> Result<T> {
        let args: Vec<_> = args.iter().map(Value::to_string).collect();
        self.run(&format!("film.{call}({})", args.join(","))).await
    }

    async fn run<T: DeserializeOwned>(&self, script: &str) -> Result<T> {
        let asked = json!({ "expression": script, "awaitPromise": true, "returnByValue": true });
        let answer: Evaluated = self.session.wait("Runtime.evaluate", asked).await?;
        Ok(serde_json::from_value(answer.read()?.value())?)
    }

    fn leave(&self) {
        drop(self.root.send("Target.disposeBrowserContext", json!({ "browserContextId": self.context })));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.leave();
    }
}

impl Take {
    /// Films a tab until it is told to stop or the video weighs too much. Nothing is kept once `is_secret` says so of
    /// the address of the page.
    pub async fn start(
        chrome: &Chrome,
        tab: &Arc<Tab>,
        codec: Codec,
        rate: u32,
        machine: &str,
        is_secret: fn(&str) -> bool,
    ) -> Result<Self> {
        let (context, session) = chrome.room().await?;
        let room = Arc::new(Room { session, root: tab.root.clone(), context });
        room.run::<Value>(SCRIPT).await?;
        let kind = encoder(&room, codec, machine).await?;
        let picture = json!({ "format": "jpeg", "quality": 80, "captureBeyondViewport": false });
        tab.raise().await?;
        let first: Value = tab.session.ask("Page.captureScreenshot", picture).await?;
        let metrics: Value = tab.session.ask("Page.getLayoutMetrics", json!({})).await?;
        let side = |name: &str| metrics["cssVisualViewport"][name].as_f64().unwrap_or_default().round();
        let (width, height) = size(side("clientWidth"), side("clientHeight"));
        let weight = weight(width, height, rate);
        let start =
            [first["data"].clone(), json!(width), json!(height), json!(kind), json!(weight), json!(RECORDING_MAX)];
        room.call::<Value>("start", &start).await?;
        let look = tab.look().await?;
        let (told, film) = watch::channel(Film::Runs);
        let filming = tokio::spawn(run(look, room.clone(), told, codec, rate, is_secret)).abort_handle();
        Ok(Self { room, film, filming })
    }

    pub fn is_running(&self) -> bool {
        matches!(*self.film.borrow(), Film::Runs)
    }

    /// The video, once it is over.
    pub fn result(&self) -> Option<Recording> {
        match &*self.film.borrow() {
            Film::Over(recording) => Some(recording.clone()),
            _ => None,
        }
    }

    pub fn is_withheld(&self) -> bool {
        matches!(*self.film.borrow(), Film::Withheld)
    }

    /// Ends it, and gives nothing when it was withheld.
    pub async fn stop(&self) -> Result<Option<Recording>> {
        if self.is_running() {
            self.room.session.send("Runtime.evaluate", json!({ "expression": "film.stop(); 0" })).await.ok();
        }
        let mut film = self.film.clone();
        let film = film.wait_for(|film| !matches!(film, Film::Runs)).await.context("the recorder is gone")?.clone();
        match film {
            Film::Over(recording) => Ok(Some(recording)),
            Film::Lost(why) => bail!("{why}"),
            Film::Runs | Film::Withheld => Ok(None),
        }
    }

    /// A piece of the video in base64.
    pub async fn read(&self, offset: u64, most: u64) -> Result<String> {
        self.room.call("read", &[offset.into(), most.into()]).await
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        self.filming.abort();
    }
}

/// What this browser calls the encoder of `codec`.
async fn encoder(room: &Room, codec: Codec, machine: &str) -> Result<String> {
    let types = json!(Codec::ALL.map(Codec::types));
    let [h264, hevc, av1]: [Option<String>; 3] = room.call("takes", &[types]).await?;
    let mut all = Codec::ALL.into_iter().zip([h264, hevc, av1]);
    if let Some(kind) = all.clone().find_map(|(other, kind)| kind.filter(|_| other == codec)) {
        return Ok(kind);
    }
    let others: Vec<_> = all.by_ref().filter(|(_, kind)| kind.is_some()).map(|(other, _)| other.label()).collect();
    let label = codec.label();
    let others = match others.join(", ") {
        none if none.is_empty() => "It records no MP4 codec.".into(),
        others => format!("It records {others}."),
    };
    bail!("{label} recording is not available on {machine}: its browser does not encode {label} into MP4. {others}")
}

/// How large a video of a page is: as large as the page within 1920 by 1080, and even, as encoders want it.
fn size(width: f64, height: f64) -> (u32, u32) {
    let scale = (1920.0 / width).min(1080.0 / height).min(1.0);
    let even = |side: f64| ((side * scale / 2.0).round() * 2.0).max(2.0) as u32;
    (even(width), even(height))
}

/// How many bits a second of it takes.
fn weight(width: u32, height: u32, rate: u32) -> u64 {
    (f64::from(width) * f64::from(height) * f64::from(rate) * 0.05).clamp(2.5e6, 50e6).round() as u64
}

fn starts(session: &Session) {
    let asked = json!({ "format": "jpeg", "quality": 80, "maxWidth": 1920, "maxHeight": 1080, "everyNthFrame": 1 });
    drop(session.send("Page.stopScreencast", json!({})));
    drop(session.send("Page.startScreencast", asked));
}

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Hands the newest picture over each time its turn comes, and lets Chrome draw no more than that.
async fn run(
    mut look: Look,
    room: Arc<Room>,
    told: watch::Sender<Film>,
    codec: Codec,
    rate: u32,
    is_secret: fn(&str) -> bool,
) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Drawn {
        data: String,
        session_id: u64,
    }
    let pace = Duration::from_secs(1) / rate - EARLY;
    let (mut turn, mut again) = (Instant::now(), None::<Instant>);
    let (mut newest, mut unread) = (None::<String>, vec![]);
    let mut drawing: Option<Later<bool>> = None;
    let mut over: Later<Result<Raw>> = {
        let room = room.clone();
        Box::pin(async move { room.call("over", &[]).await })
    };
    starts(&look.session);
    let mut changes = look.tab.changes();
    changes.mark_changed();
    let film = loop {
        tokio::select! {
            // At once: Chrome can send the last pictures of a page after the tab has left it.
            Ok(()) = changes.changed() => {
                if is_secret(&changes.borrow_and_update().url) {
                    room.leave();
                    break Film::Withheld;
                }
            }
            event = look.events.recv() => {
                let Some(event) = event else { break Film::Lost("the browser tab closed while it was recorded".into()) };
                let Ok(Drawn { data, session_id }) = event.read() else { continue };
                (newest, again) = (Some(data), None);
                unread.push(session_id);
            }
            () = sleep_until(turn), if newest.is_some() && drawing.is_none() => {
                turn = Instant::now() + pace;
                let count = if unread.len() < WAITING { unread.len() } else { unread.len() - 1 };
                if unread.len() >= WAITING {
                    again = Some(Instant::now() + RESTS);
                }
                for number in unread.drain(..count) {
                    drop(look.session.send("Page.screencastFrameAck", json!({ "sessionId": number })));
                }
                let (room, picture) = (room.clone(), json!(newest.take()));
                drawing = Some(Box::pin(async move { room.call("show", &[picture]).await.unwrap_or_default() }));
            }
            _ = async { match &mut drawing { Some(drawing) => drawing.await, None => pending().await } } => drawing = None,
            () = sleep_until(again.unwrap_or(turn)), if again.is_some() => {
                again = None;
                unread.clear();
                starts(&look.session);
            }
            raw = &mut over => break match raw {
                Ok(raw) => Film::Over(raw.told(codec, rate)),
                Err(error) => Film::Lost(format!("the recorder failed: {error:#}")),
            },
        }
    };
    told.send_replace(film);
}

/// What the page that encodes says of its video.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    bytes: u64,
    duration_ms: u64,
    frames: u64,
    reason: Ending,
    error: Option<String>,
    r#type: String,
}

impl Raw {
    fn told(self, asked: Codec, rate: u32) -> Recording {
        let name = self.r#type.to_lowercase();
        let has = |names: [&str; 2]| names.iter().any(|codec| name.contains(codec));
        let codec = match () {
            () if has(["avc1", "avc3"]) => Codec::H264,
            () if has(["hvc1", "hev1"]) => Codec::Hevc,
            () if has(["av01", "av01"]) => Codec::Av1,
            () => asked,
        };
        let other = || format!("The browser encoded {} instead of {}", codec.label(), asked.label());
        let (reason, error) = if codec == asked { (self.reason, self.error) } else { (Ending::Error, Some(other())) };
        Recording {
            id: String::from_utf8_lossy(&api::random::<20>("")).into(),
            mime: "video/mp4".into(),
            bytes: self.bytes,
            duration_ms: self.duration_ms,
            frame_rate: Some(rate),
            frames: Some(self.frames),
            codec: Some(codec),
            reason,
            error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use tokio::{sync::mpsc::unbounded_channel, time::timeout};

    /// The pictures of such a page can come once the tab has left it.
    #[tokio::test]
    async fn a_film_is_thrown_away_as_soon_as_its_tab_goes_where_no_picture_may_be_taken() {
        let (root, _events) = Wire::new(unbounded_channel().0).session("");
        let tab = Tab::attach(&root, "view", "tab", Some("frame".into()), None, unbounded_channel().0);
        let room = Room { session: root.sibling("room").0, root: root.clone(), context: "room".into() };
        let (told, mut film) = watch::channel(Film::Runs);
        let is_secret = |url: &str| url == "https://secret/";
        let look = tab.look().await.unwrap();
        tokio::spawn(run(look, Arc::new(room), told, Codec::H264, 30, is_secret));
        for url in ["https://plain/", "https://secret/"] {
            tokio::task::yield_now().await;
            assert!(matches!(*film.borrow(), Film::Runs));
            tab.page.send_modify(|page| page.url = url.into());
        }
        let film = film.wait_for(|film| !matches!(film, Film::Runs));
        let film = timeout(Duration::from_secs(5), film).await.expect("it ends without a picture").unwrap();
        assert!(matches!(*film, Film::Withheld));
    }

    #[test]
    fn a_video_is_even_and_no_larger_than_a_screen() {
        for (page, video) in [
            ((1280.0, 800.0), (1280, 800)),
            ((375.0, 667.0), (376, 668)),
            ((3840.0, 2160.0), (1920, 1080)),
            ((1000.0, 4320.0), (250, 1080)),
            ((1.0, 1.0), (2, 2)),
        ] {
            assert_eq!(size(page.0, page.1), video);
        }
        assert_eq!((weight(376, 668, 30), weight(1920, 1080, 60)), (2_500_000, 6_220_800));
    }
}
