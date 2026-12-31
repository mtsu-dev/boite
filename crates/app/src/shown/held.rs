//! What a person wants of a file of a conversation, and where it stands.

use crate::link::Link;
use api::MessageId;
use std::path::PathBuf;

/// A part of a message.
pub type Which = (MessageId, usize);

/// Where it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// So many bytes of it came.
    Coming(u64),
    There(PathBuf),
    /// What was wanted of it, and why it did not come.
    Failed(Want, String),
}

/// What a person wants of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// In the program that the system has for it.
    Open,
    Save,
    /// In its folder, once it is saved.
    Show,
    /// In another program, which the person chooses.
    Send,
    /// In the folder of its conversation.
    Keep,
    /// To hear it here, or a pause.
    Play,
    /// To hear it from this second on.
    From(f64),
    /// To play it here: its own place says what became of it.
    Film,
}

impl Want {
    /// Whether the system is given the file, or its folder.
    pub const fn leaves(self) -> bool {
        matches!(self, Self::Open | Self::Show | Self::Send)
    }

    /// Where a sound begins.
    pub const fn second(self) -> f64 {
        if let Self::From(second) = self { second } else { 0.0 }
    }

    pub const fn heard(self) -> bool {
        matches!(self, Self::Play | Self::From(_))
    }
}

/// What the core gives to have a file: its address there, or all of it in base64.
pub enum Source {
    Address(String),
    /// The one where a browser reads it as a page.
    Page(String),
    Whole(String),
}

impl Source {
    /// The same as the core of this computer has it, which passes on what is for another machine.
    pub fn by(self, link: &Link) -> Self {
        match self {
            Self::Address(path) => Self::Address(link.path(&path)),
            Self::Page(path) => Self::Page(link.path(&path)),
            Self::Whole(data) => Self::Whole(data),
        }
    }
}

/// How far it is.
pub enum Step {
    Given(Source),
    There(PathBuf),
    /// The names that are taken in the folder of the conversation.
    Taken(Vec<String>),
    /// All of a sound, in memory.
    Sound(Vec<u8>),
}

/// The most a sound may weigh to be heard here.
pub const HEAVIEST: usize = 256 << 20;

/// A name of no more bytes than this, with its ending.
pub fn cut(name: &str, most: usize) -> String {
    let (stem, ending) = split(name);
    let ending = if ending.len() < most / 2 { ending } else { "" };
    let stem = if ending.is_empty() { name } else { stem };
    let end = stem.floor_char_boundary(most - ending.len());
    if end == stem.len() { name.into() } else { format!("{}{ending}", stem[..end].trim_end()) }
}

/// A name without its ending, and the ending with its dot.
pub fn split(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len()))
}
