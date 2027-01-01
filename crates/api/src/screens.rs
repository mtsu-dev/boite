//! The screen that the agent of a conversation has a program on, a game most often, where the system gives it one. A
//! person watches it live, and takes the mouse and the keyboard.

mod act;

pub use act::{Act, Point};

use crate::{
    Audience::Watchers,
    DEVICE, Done, ThreadId, Time,
    call::{events, methods},
    mobiles::{After, Chunk, Picture},
    none,
    text::{texts, words},
    threads::ThreadParams,
};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// The most things that are done at once.
pub const MOST: usize = 64;

methods! {
    List = "screens.list" (ThreadParams) -> Shows, DEVICE;
    /// The answer comes with the next pictures, or after about a second without any.
    Stream = "screens.stream" (StreamParams) -> Film, DEVICE;
    /// Whoever had the mouse and the keyboard loses them.
    Take = "screens.take" (ScreenParams) -> Taken, DEVICE;
    Input = "screens.input" (InputParams) -> Done, DEVICE;
    Release = "screens.release" (HandParams) -> Done, DEVICE;
}

events! {
    Changed = "screens.changed", |changed| Watchers(changed.thread_id), DEVICE;
}

/// One run of one program: the next one has another.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScreenId(String);

impl ScreenId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScreenId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for ScreenId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let is_right = |c: char| c.is_ascii_alphanumeric() || "._:-".contains(c);
        if (1..=120).contains(&text.len()) && text.chars().all(is_right) {
            Ok(Self(text.into()))
        } else {
            Err("screenId must be an id from screens.list")
        }
    }
}

texts!(ScreenId);

words! {
    Playing {
        Starting = "starting",
        Live = "live",
        /// The program is over, and its screen with it.
        Ended = "ended",
        Failed = "failed",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub id: ScreenId,
    /// The command that runs there.
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub since: Time,
    /// What [`Take`] answered to whoever has the mouse and the keyboard.
    #[serde(default, skip_serializing_if = "none")]
    pub hand: Option<String>,
}

/// The screens of a conversation, the oldest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shows {
    pub screens: Vec<Screen>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub screens: Vec<Screen>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenParams {
    pub thread_id: ThreadId,
    pub screen_id: ScreenId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamParams {
    pub thread_id: ThreadId,
    pub screen_id: ScreenId,
    /// The client plays no film: each chunk is a JPEG, and only the last one matters.
    #[serde(default, skip_serializing_if = "none")]
    pub pictures: Option<bool>,
    /// The last picture it has.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<After>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Film {
    pub screen_id: ScreenId,
    pub state: Playing,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
    /// Its codec is `jpeg` when each chunk is a picture by itself.
    #[serde(flatten)]
    pub picture: Option<Picture>,
    /// What is new since [`StreamParams::after`], or all since the last whole picture.
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Taken {
    /// Goes with everything that is done with it.
    pub hand: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandParams {
    pub thread_id: ThreadId,
    pub screen_id: ScreenId,
    pub hand: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InputParams {
    #[serde(flatten)]
    pub with: HandParams,
    /// In the order they were done.
    pub inputs: Vec<Act>,
}
