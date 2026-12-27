//! The videos of the tabs that a person records: where each stands, and how it comes among their downloads. That goes on
//! when they look at something else.

use super::deeds::command;
use crate::{app::Order, ask::Ask, link::Link, panel::Asks, shown, store::News};
use api::{
    Problem, ThreadId,
    browser::{Action, Codec, Command, Ending, RECORDING_CHUNK, Recording, Reply},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use egui::{Context, Id};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Sender, channel},
    },
};

/// How a person has their videos made.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
    pub rate: u32,
    pub codec: Codec,
}

impl Default for Film {
    fn default() -> Self {
        Self { rate: 30, codec: Codec::default() }
    }
}

#[derive(Clone)]
pub enum Step {
    /// The core was asked to begin.
    Starts,
    Runs,
    /// It ends, and is on its way here.
    Saves,
    There(PathBuf, Ending),
    Lost,
    Failed(String),
}

/// One of them, by the name of its tab.
#[derive(Clone)]
struct Take {
    thread: ThreadId,
    tab: String,
    step: Step,
}

/// All of them, for as long as the window is open.
#[derive(Clone, Default)]
pub struct Takes(Arc<Mutex<Vec<Take>>>);

impl Takes {
    /// Those of the window, which the surface comes and goes without.
    pub fn of(ctx: &Context) -> Self {
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Self>(Id::unique("takes")).clone())
    }

    fn with<T>(&self, does: impl FnOnce(&mut Vec<Take>) -> T) -> T {
        does(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn put(&self, thread: ThreadId, tab: &str, step: Step) {
        self.with(|all| {
            all.retain(|take| take.tab != tab);
            all.push(Take { thread, tab: tab.into(), step });
        });
    }

    pub fn step(&self, tab: &str) -> Option<Step> {
        self.with(|all| all.iter().find(|take| take.tab == tab).map(|take| take.step.clone()))
    }

    pub fn runs(&self, tab: &str) -> bool {
        matches!(self.step(tab), Some(Step::Runs))
    }

    /// What a person is told of the last one of this conversation that is over, with the name of its tab.
    pub fn over(&self, thread: ThreadId) -> Option<(String, Step)> {
        let is_over =
            |take: &&Take| take.thread == thread && matches!(take.step, Step::There(..) | Step::Lost | Step::Failed(_));
        self.with(|all| all.iter().rev().find(is_over).map(|take| (take.tab.clone(), take.step.clone())))
    }

    pub fn forget(&self, tab: &str) {
        self.with(|all| all.retain(|take| take.tab != tab));
    }

    /// Those whose tab is gone are lost.
    pub fn lose(&self, thread: ThreadId, known: impl Fn(&String) -> bool) {
        self.with(|all| {
            for take in all.iter_mut().filter(|take| take.thread == thread && !known(&take.tab)) {
                if matches!(take.step, Step::Runs | Step::Starts) {
                    take.step = Step::Lost;
                }
            }
        });
    }

    /// Records the tab of this name. Its video is called as the page.
    pub fn start(&self, asks: &Asks, (tab, name): (String, String), Film { rate, codec }: Film) {
        self.put(asks.thread, &tab, Step::Starts);
        let action = Action::RecordingStart { indicators: Some(true), frame_rate: Some(rate), codec: Some(codec) };
        let one = One { takes: self.clone(), thread: asks.thread, tab, name, closes: false };
        asks.link.try_ask::<Command>(one.command(action), move |answer| {
            match answer.map_err(|problem| (says(&problem), problem.message)) {
                Ok(_) => one.put(Step::Runs),
                Err((says, _)) if says == "take-running" => one.put(Step::Runs),
                // One that never came here waits: it is what comes of this.
                Err((says, _)) if says == "take-kept" => return one.stop(),
                Err((_, why)) => one.put(Step::Failed(why)),
            }
            News::Done
        });
    }

    /// Ends it and has it here, then closes its tab if it `closes`.
    pub fn stop(&self, asks: &Asks, (tab, name): (String, String), closes: bool) {
        let one = One { takes: self.clone(), thread: asks.thread, tab, name, closes };
        one.ends(asks.link);
    }
}

fn says(problem: &Problem) -> String {
    let data = problem.data.as_ref();
    data.and_then(|data| data["says"].as_str()).unwrap_or_default().into()
}

/// One on its way here.
#[derive(Clone)]
struct One {
    takes: Takes,
    thread: ThreadId,
    tab: String,
    name: String,
    closes: bool,
}

impl One {
    fn put(&self, step: Step) {
        self.takes.put(self.thread, &self.tab, step);
    }

    fn command(&self, action: Action) -> api::browser::CommandParams {
        command(self.thread, Some(self.tab.clone()), action)
    }

    fn stop(self) -> News {
        then("video", move |link| self.ends(link))
    }

    fn ends(&self, link: &Link) {
        self.put(Step::Saves);
        let one = self.clone();
        link.try_ask::<Command>(self.command(Action::RecordingStop), move |answer| {
            match answer {
                Ok(Reply { recording: Some(video), .. }) => {
                    return then("video", move |link| one.clone().fetch(link, video.clone()));
                }
                Ok(_) => one.put(Step::Lost),
                Err(problem) => one.put(Step::Failed(problem.message)),
            }
            News::Done
        });
    }

    /// Writes it down as it comes. The core has it until all of it is there.
    fn fetch(self, link: &Link, video: Recording) {
        let (give, got) = channel::<Result<Vec<u8>, String>>();
        let ending = if video.mime.contains("webm") { "webm" } else { "mp4" };
        let read = Read { one: self.clone(), id: video.id.clone(), give };
        read.from(link, 0);
        link.aside(move || {
            let saved = shown::save(&format!("{}.{ending}", self.name), |file| {
                let mut left = video.bytes;
                while left > 0 {
                    // Nobody gives any more once the core is away.
                    let piece = got.recv().map_err(|_| io::ErrorKind::UnexpectedEof)?.map_err(io::Error::other)?;
                    file.write_all(&piece)?;
                    left = left.saturating_sub(piece.len() as u64);
                }
                Ok(())
            });
            match saved {
                Ok(path) => {
                    self.put(Step::There(path, video.reason));
                    then("video", move |link| self.leave(link, video.id.clone()))
                }
                Err(why) => {
                    self.put(Step::Failed(why.to_string()));
                    News::Done
                }
            }
        });
    }

    /// The core keeps no copy, nor the tab when that was to close.
    fn leave(&self, link: &Link, recording_id: String) {
        let one = self.clone();
        link.try_ask::<Command>(self.command(Action::RecordingDiscard { recording_id }), move |_| {
            if !one.closes {
                return News::Done;
            }
            then("close", move |link| {
                link.try_ask::<Command>(one.command(Action::Close { manual: true }), |_| News::Done);
            })
        });
    }
}

/// The pieces of one, each asked for once the last came.
#[derive(Clone)]
struct Read {
    one: One,
    id: String,
    give: Sender<Result<Vec<u8>, String>>,
}

impl Read {
    fn from(self, link: &Link, offset: u64) {
        let action = Action::RecordingRead { recording_id: self.id.clone(), offset, max_bytes: Some(RECORDING_CHUNK) };
        link.try_ask::<Command>(self.one.command(action), move |answer| {
            let piece = answer.map_err(|problem| problem.message).and_then(|reply| {
                let value = reply.value.unwrap_or_default();
                let piece = BASE64_STANDARD.decode(value["base64"].as_str().unwrap_or_default());
                piece.map(|piece| (piece, value["done"] == true)).map_err(|error| error.to_string())
            });
            let (piece, done) = piece.map_or_else(|why| (Err(why), true), |(piece, done)| (Ok(piece), done));
            let next = offset + piece.as_ref().map_or(0, |piece| piece.len() as u64);
            if self.give.send(piece).is_err() || done || next == offset {
                return News::Done;
            }
            then("video", move |link| self.clone().from(link, next))
        });
    }
}

fn then(name: &'static str, run: impl Fn(&Link) + Send + Sync + 'static) -> News {
    News::Then(Box::new(Order::Ask(Ask::by(name, run))))
}
