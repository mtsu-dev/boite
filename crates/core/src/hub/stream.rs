//! What a client hears of a message while it is written.
//!
//! A command that runs draws its output again and again, and a phone with its cards folded shows none of it. So a
//! client says which [channels](Channel) of a conversation it takes, and hears of a call that ended what its pages
//! have of it.

use super::Frame;
use crate::messages;
use api::{
    Event, Json, MessageId, ThreadId,
    messages::{Channel, Channels, Delta, Light, Part, PartChanged, Tool, ToolStatus},
};
use std::collections::{HashMap, HashSet};

/// Something new in a message.
#[derive(Clone, Debug)]
pub enum Piece {
    /// More text at the end of a part, which this channel has.
    More(Channel, Delta),
    Part(Box<Changed>),
}

/// A part as it is now.
#[derive(Clone, Debug)]
pub struct Changed {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
    pub part: Part,
}

/// How one client reads what is written.
#[derive(Default)]
pub struct Ear {
    /// What its pages leave out.
    pub light: Light,
    /// The conversations of which it does not take everything.
    channels: HashMap<ThreadId, HashSet<Channel>>,
    /// The calls that run as it last heard of them, where it does not hear what they write.
    bare: HashMap<(ThreadId, MessageId, usize), Frame>,
}

/// The ways there are to tell it.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Whole,
    /// As a page has it, with the inputs of calls or without.
    Light(Light),
    /// A call that runs, without what it wrote.
    Bare,
}

impl Ear {
    /// Takes these channels from here on, or all of them. Gives those it did not take before.
    pub fn choose(&mut self, thread: ThreadId, channels: Option<&Channels>) -> Vec<Channel> {
        let wanted = |channel: &Channel| channels.is_none_or(|channels| channels.0.contains(channel));
        let before = self.forget(thread);
        let now: HashSet<_> = Channel::ALL.into_iter().filter(wanted).collect();
        let new = Channel::ALL
            .into_iter()
            .filter(|one| now.contains(one) && before.as_ref().is_some_and(|had| !had.contains(one)));
        let new = new.collect();
        if now.len() < Channel::ALL.len() {
            self.channels.insert(thread, now);
        }
        new
    }

    pub fn forget(&mut self, thread: ThreadId) -> Option<HashSet<Channel>> {
        self.bare.retain(|(of, ..), _| *of != thread);
        self.channels.remove(&thread)
    }

    /// How this client hears of it, if it does.
    pub fn look(&self, piece: &Piece) -> Option<Look> {
        let takes = |thread, channel| self.channels.get(&thread).is_none_or(|channels| channels.contains(&channel));
        let part = match piece {
            Piece::More(channel, delta) => return takes(delta.thread_id, *channel).then_some(Look::Whole),
            Piece::Part(part) => part,
        };
        match &part.part {
            Part::Text(_) | Part::Thinking(_) => takes(part.thread_id, Channel::Text).then_some(Look::Whole),
            Part::Tool(Tool { status: ToolStatus::Running, .. }) if !takes(part.thread_id, Channel::Tools) => None,
            Part::Tool(Tool { status: ToolStatus::Running, .. }) if !takes(part.thread_id, Channel::LiveOutput) => {
                Some(Look::Bare)
            }
            // What came of a call is for everybody.
            Part::Tool(tool) if tool.status != ToolStatus::Running => Some(Look::Light(self.light)),
            _ => Some(Look::Whole),
        }
    }

    /// Whether this says more than what it last heard. Of a call that is told bare, most of what changes is left out.
    pub fn is_news(&mut self, piece: &Piece, look: Look, frame: &Frame) -> bool {
        let Piece::Part(changed) = piece else { return true };
        let Changed { thread_id, message_id, part_index, .. } = &**changed;
        let place = (*thread_id, *message_id, *part_index);
        if look != Look::Bare {
            self.bare.remove(&place);
            return true;
        }
        self.bare.insert(place, frame.clone()).is_none_or(|before| !before.is_same(frame))
    }
}

impl Ear {
    /// What this client gets of a piece, by itself.
    pub fn hear(&mut self, piece: &Piece) -> Option<Frame> {
        let look = self.look(piece)?;
        let frame = piece.frame(look);
        self.is_news(piece, look, &frame).then_some(frame)
    }
}

impl Piece {
    pub fn thread(&self) -> ThreadId {
        match self {
            Self::More(_, delta) => delta.thread_id,
            Self::Part(part) => part.thread_id,
        }
    }

    /// The event that tells of it.
    pub fn event(&self) -> &'static str {
        match self {
            Self::More(..) => Delta::NAME,
            Self::Part(_) => PartChanged::NAME,
        }
    }

    pub fn frame(&self, look: Look) -> Frame {
        let Changed { thread_id, message_id, part_index, part } = match self {
            Self::More(_, delta) => return Frame::event(delta),
            Self::Part(part) => &**part,
        };
        let copy = match (look, part) {
            (Look::Light(light), part) => messages::live(part, light),
            (Look::Bare, Part::Tool(tool)) if tool.output.as_ref().is_some_and(|output| !output.is_empty()) => {
                Some(Part::Tool(Tool { output: Some(String::new()), output_deferred: Some(true), ..tool.clone() }))
            }
            _ => None,
        };
        let part = Json::new(copy.as_ref().unwrap_or(part));
        Frame::event(&PartChanged { thread_id: *thread_id, message_id: *message_id, part_index: *part_index, part })
    }
}
