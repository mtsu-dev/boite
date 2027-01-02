//! Methods and events: a name on the wire, tied to the types that travel under it.

use crate::ThreadId;
use serde::{Serialize, de::DeserializeOwned};

/// Something a client asks of the core.
pub trait Method: 'static {
    const NAME: &'static str;
    const CALLERS: Callers;
    type Params: Serialize + DeserializeOwned + Send + 'static;
    type Answer: Serialize + DeserializeOwned + Send + 'static;
}

/// Who may call a method besides the owner, who may call all of them.
pub type Callers = u8;
pub const OWNER: Callers = 0;
/// A phone or a browser the owner paired.
pub const DEVICE: Callers = 1;
/// An agent, from inside its own thread.
pub const AGENT: Callers = 2;

/// Something the core tells its clients. The payload is the event.
pub trait Event: Serialize {
    const NAME: &'static str;
    /// Who may hear it besides the owner.
    const HEARERS: Callers;

    fn audience(&self) -> Audience;
}

/// Whom an event is for. It is also what a client watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Audience {
    Everyone,
    /// The same, of what is about this conversation: a device that may not know of it hears nothing.
    About(ThreadId),
    /// Every person, and the agents of this project only.
    Members(crate::ProjectId),
    /// The clients that have this conversation open.
    Watchers(ThreadId),
    /// The clients that have this conversation open, or its parent, which comes last.
    Family(ThreadId, ThreadId),
    /// The clients that have this terminal open.
    Terminal(crate::terminals::TerminalId),
}

/// Declares the methods of a domain: `Name = "wire.name" (Params) -> Answer, CALLERS;`
macro_rules! methods {
    ($($(#[$doc:meta])* $name:ident = $wire:literal ($params:ty) -> $answer:ty, $callers:expr;)+) => {$(
        $(#[$doc])*
        pub struct $name;

        impl $crate::Method for $name {
            const NAME: &'static str = $wire;
            const CALLERS: $crate::Callers = $callers;
            type Params = $params;
            type Answer = $answer;
        }
    )+};
}

/// Declares which payloads are events, whom each is for and who may hear it:
/// `Payload = "wire.name", |event| Audience, CALLERS;`
macro_rules! events {
    ($($(#[$doc:meta])* $payload:ty = $wire:literal, |$event:pat_param| $audience:expr, $hearers:expr;)+) => {$(
        impl $crate::Event for $payload {
            const NAME: &'static str = $wire;
            const HEARERS: $crate::Callers = $hearers;

            fn audience(&self) -> $crate::Audience {
                let $event = self;
                $audience
            }
        }
    )+};
}

pub(crate) use {events, methods};
