//! One screen that is watched: a connection to the system, which films it for as long as that is open.

use super::{Hand, pictures, tell};
use crate::{
    App,
    boiteos::{self, SILENT},
    error::log,
    reel::Roll,
    words,
};
use anyhow::{Context, Result, bail, ensure};
use api::{ThreadId, mobiles::Size, screens::ScreenId};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{future::pending, io, sync::Arc};
use tokio::{
    io::{AsyncBufRead, AsyncReadExt, AsyncWriteExt, BufReader, split},
    sync::mpsc,
};

const FASTEST: u32 = 24;
const SIDE: u32 = 1280;
/// The largest picture, in bytes.
const LARGEST: usize = 16 << 20;
/// What a film is called whose pictures are each a JPEG.
pub const JPEG: &str = "jpeg";

pub struct View {
    pub thread: ThreadId,
    id: ScreenId,
    pub film: Arc<Roll>,
    /// The same, for the clients that play no film.
    pictures: Mutex<Option<Arc<Roll>>>,
    pub hand: Mutex<Option<Hand>>,
    tells: mpsc::UnboundedSender<Value>,
}

/// What the system says, one of them on each line.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Said {
    viewing: Option<Viewing>,
    frame: Option<Frame>,
    ended: Option<Ended>,
    refused: Option<Value>,
    error: Option<String>,
    why: Option<String>,
}

#[derive(Deserialize)]
struct Viewing {
    codec: String,
    width: u32,
    height: u32,
    screen_width: u32,
    screen_height: u32,
}

#[derive(Deserialize)]
struct Frame {
    key: bool,
    pts_us: u64,
    /// How many come right after the line.
    bytes: usize,
}

#[derive(Deserialize)]
struct Ended {
    why: String,
    #[serde(default)]
    detail: String,
}

impl View {
    pub fn open(app: &'static App, thread: ThreadId, id: ScreenId) -> Arc<Self> {
        let (tells, told) = mpsc::unbounded_channel();
        let (film, pictures, hand) = (Arc::default(), Mutex::default(), Mutex::default());
        let view = Arc::new(Self { thread, id, film, pictures, hand, tells });
        host::task::spawn(view.clone().keep(app, told));
        view
    }

    pub fn is_live(&self) -> bool {
        let reel = self.film.reel.borrow();
        reel.end.is_none() && reel.picture().is_some()
    }

    pub fn tell(&self, lines: Vec<Value>) {
        for line in lines {
            // Nobody is there any more once it ended, and nothing is down.
            self.tells.send(line).ok();
        }
    }

    /// The film as one JPEG after another, which starts with the first who asks for it.
    pub async fn pictures(&self) -> Arc<Roll> {
        self.film.wait(None).await;
        if self.film.reel.borrow().picture().is_none_or(|picture| picture.codec == JPEG) {
            return self.film.clone();
        }
        let mut pictures = self.pictures.lock();
        if let Some(roll) = &*pictures {
            let is_over = roll.reel.borrow().end.as_ref().is_some_and(|end| match end.why {
                Some(_) => end.at.elapsed() >= super::SULKS,
                None => true,
            });
            if !is_over {
                return roll.clone();
            }
        }
        let roll = Arc::<Roll>::default();
        *pictures = Some(roll.clone());
        host::task::spawn(pictures::make(self.film.clone(), roll.clone()));
        roll
    }

    /// Watches it until it ends or nobody looks.
    async fn keep(self: Arc<Self>, app: &'static App, told: mpsc::UnboundedReceiver<Value>) {
        let mut reel = self.film.reel.subscribe();
        let why = tokio::select! {
            () = async { drop(reel.wait_for(|reel| reel.end.is_some()).await) } => None,
            () = self.forgotten(app) => None,
            ended = self.follow(told) => ended.err().map(|error| {
                // A connection that breaks, in the middle of a picture or not, only says that it is away.
                if error.is::<io::Error>() { SILENT.into() } else { words::start(&format!("{error:#}"), 300) }
            }),
        };
        if let Some(why) = &why {
            log!("{}: its screen {} cannot be watched: {why}", self.thread, self.id);
        }
        self.film.end(why);
        if self.hand.lock().take().is_some() {
            app.write(|tx| {
                tell(tx, self.thread);
                Ok(())
            })
            .ok();
        }
    }

    /// Ends once nobody asks for more. The next who does opens another.
    async fn forgotten(&self, app: &'static App) {
        loop {
            self.film.asked.forgotten().await;
            let mut all = app.screens.0.lock();
            if self.film.asked.is_forgotten() {
                all.views.retain(|_, view| !std::ptr::eq(&raw const **view, self));
                return;
            }
        }
    }

    async fn follow(&self, mut told: mpsc::UnboundedReceiver<Value>) -> Result<()> {
        let socket = boiteos::socket().context("BoiteOS is not there any more")?;
        let (reads, mut writes) = split(host::dial(&socket).await?);
        let ask = json!({ "do": "view", "id": self.id, "max_fps": FASTEST, "max_side": SIDE });
        writes.write_all(format!("{}\n", json!({ "op": "screen", "screen": ask })).as_bytes()).await?;
        let tell = async {
            while let Some(line) = told.recv().await {
                writes.write_all(format!("{line}\n").as_bytes()).await?;
            }
            pending().await
        };
        let mut reads = BufReader::new(reads);
        tokio::select! {
            ended = self.hear(&mut reads) => ended,
            lost = tell => lost,
        }
    }

    async fn hear(&self, reads: &mut (impl AsyncBufRead + Unpin)) -> Result<()> {
        loop {
            let said: Said = serde_json::from_value(boiteos::line(reads).await?)?;
            if let Some(Viewing { codec, width, height, screen_width, screen_height }) = said.viewing {
                ensure!(width.min(height).min(screen_width).min(screen_height) > 0, "its screen has no size");
                ensure!(matches!(&*codec, "h264" | JPEG), "its film is in {codec}, which Boite cannot show");
                self.film.reel.send_modify(|reel| {
                    reel.screen = Some(Size { width: screen_width, height: screen_height });
                    reel.begin(Size { width, height }, (codec == JPEG).then_some(codec));
                });
            } else if let Some(Frame { key, pts_us, bytes }) = said.frame {
                ensure!(bytes <= LARGEST, "BoiteOS sent a picture of {bytes} bytes");
                let mut picture = vec![0; bytes];
                reads.read_exact(&mut picture).await?;
                self.film.reel.send_modify(|reel| reel.add(key, pts_us, &picture));
            } else if let Some(Ended { why, detail }) = said.ended {
                ensure!(why != "failed", "{detail}");
                return Ok(());
            } else if let Some(error) = said.error {
                bail!("{}", [Some(error), said.why].into_iter().flatten().collect::<Vec<_>>().join(": "));
            } else if said.refused.is_some() {
                // Why could name what was typed.
                log!("{}: BoiteOS refused something done on its screen", self.thread);
            }
        }
    }
}
