//! Why something did not happen: a reason to show the person who asked, or a fault of ours to log.

use api::{Problem, code};
use serde_json::Value;
use std::fmt::Display;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    /// The caller can do something about it. The text is shown as it is.
    Refused(String),
    /// The same, for a client that acts on it: the JSON says which refusal it is.
    Because(String, Value),
    NotFound(String),
    /// The same, for a client that acts on it.
    Gone(String, Value),
    /// This build knows no such method.
    Unknown(String),
    /// Someone else may do it, this caller may not.
    Unauthorized(String),
    /// The same, for a caller that acts on it.
    Closed(String, Value),
    /// A device that was let in once and is not any more, with our signature for it to believe that.
    Removed(Value),
    /// This core is in no group, so it knows no device: said to one that has a key, with our signature.
    Ungrouped(Value),
    /// The parameters make no sense. Names the field and what it should have been.
    Invalid(String),
    /// Not now: something this needs is away.
    Unavailable(String),
    /// Our fault. The log has it whole, the caller is only told that it failed.
    Internal(anyhow::Error),
}

/// Every error of a library is ours until someone says otherwise, so `?` just works.
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(error: E) -> Self {
        Self::Internal(error.into())
    }
}

impl Error {
    pub fn missing(kind: &str, id: impl Display) -> Self {
        Self::NotFound(format!("There is no {kind} {id}."))
    }

    /// For the few places that end the process on an error.
    pub fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Internal(error) => error,
            error => anyhow::anyhow!(error.problem().message),
        }
    }

    pub fn problem(&self) -> Problem {
        let (code, message) = match self {
            Self::Refused(message) | Self::Because(message, _) => (code::REFUSED, message.as_str()),
            Self::NotFound(message) | Self::Gone(message, _) => (code::NOT_FOUND, message.as_str()),
            Self::Unknown(message) => (code::UNKNOWN_METHOD, message.as_str()),
            Self::Unauthorized(message) | Self::Closed(message, _) => (code::UNAUTHORIZED, message.as_str()),
            Self::Removed(proof) => {
                let message = "This device was removed. Pair it again.".into();
                return Problem { code: code::UNAUTHORIZED, message, data: Some(proof.clone()) };
            }
            Self::Ungrouped(proof) => {
                let message = "This machine belongs to no group.".into();
                return Problem { code: code::UNAVAILABLE, message, data: Some(proof.clone()) };
            }
            Self::Invalid(message) => (code::INVALID_PARAMS, message.as_str()),
            Self::Unavailable(message) => (code::UNAVAILABLE, message.as_str()),
            Self::Internal(_) => (code::INTERNAL, "Something went wrong. Try again."),
        };
        let data = match self {
            Self::Because(_, data) | Self::Gone(_, data) | Self::Closed(_, data) => Some(data.clone()),
            _ => None,
        };
        Problem { code, message: message.into(), data }
    }
}

/// Leaves the function with [`Error::Refused`]: `refuse!("{name} is running.")`.
macro_rules! refuse {
    ($($text:tt)+) => {
        return Err($crate::error::Error::Refused(format!($($text)+)))
    };
}

pub(crate) use refuse;

/// One line in the [log](crate::logs) of the core. It is a warning, for a core at work has nothing to say, unless
/// another level comes first: `log!(Info, "{thread}: resumed")`. One about a conversation begins with its id.
macro_rules! log {
    ($level:ident, $($text:tt)+) => {
        $crate::logs::write(::api::logs::Level::$level, module_path!(), line!(), format_args!($($text)+))
    };
    ($($text:tt)+) => {
        $crate::error::log!(Warn, $($text)+)
    };
}

pub(crate) use log;
