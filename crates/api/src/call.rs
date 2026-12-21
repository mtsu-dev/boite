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

    fn audience(&self) -> Audience;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    Everyone,
    /// The clients that have this conversation open.
    Watchers(ThreadId),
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

/// Declares which payloads are events, and who hears them: `Payload = "wire.name", |event| Audience;`
macro_rules! events {
    ($($(#[$doc:meta])* $payload:ty = $wire:literal, |$event:pat_param| $audience:expr;)+) => {$(
        impl $crate::Event for $payload {
            const NAME: &'static str = $wire;

            fn audience(&self) -> $crate::Audience {
                let $event = self;
                $audience
            }
        }
    )+};
}

pub(crate) use {events, methods};
