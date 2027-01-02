//! Why something did not happen: a reason to show the person who asked, or a fault of ours to log.

use crate::words;
use api::{Problem, code};
use rusqlite::ErrorCode;
use serde_json::{Value, json};
use std::{
    fmt::Display,
    io::{self, ErrorKind},
};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    /// The caller can do something about it. The text is shown as it is. One that begins with a parameter and what it
    /// takes, `limit: expected 1 to 200` or `enabled must be a boolean`, reaches the client as [`Error::Invalid`].
    Refused(String),
    /// The same, for a client that acts on it: the JSON says which refusal it is, so it stays one whatever its words.
    /// One that a person reads on a screen has a code there, `says`, and what the text names: the interface has its
    /// own words for it, in the language of that person.
    Because(String, Value),
    NotFound(String),
    /// The same, for a client that acts on it.
    Gone(String, Value),
    /// This build knows no such method.
    Unknown(String),
    /// Whoever asks did not show who they are.
    Unauthorized(String),
    /// A device that was let in once and is not any more, with our signature for it to believe that.
    Removed(Value),
    /// This core is in no group, so it knows no device: said to one that has a key, with our signature.
    Ungrouped(Value),
    /// The parameters make no sense. Begins with the field, then says what it should have been: `limit: expected ...`.
    Invalid(String),
    /// The same, when its data is not what the text says.
    Wrong(String, Value),
    /// Not now: something this needs is away.
    Unavailable(String),
    /// The same, for a client that acts on it.
    Away(String, Value),
    /// The group of this machine has not told it of that device yet. It is about to: a hello waits for that.
    Unheard,
    /// Our fault. The log has it whole, the caller is only told that it failed.
    Internal(anyhow::Error),
}

/// Every error of a library is ours until someone says otherwise, so `?` just works.
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(error: E) -> Self {
        Self::Internal(error.into())
    }
}

/// How many letters of a text a client is told in an error. One that is longer holds what it sent itself.
const TOLD: usize = 16_000;
/// Between a parameter and what it takes.
const MUST: &str = " must be ";

impl Error {
    pub fn missing(kind: &str, id: impl Display) -> Self {
        let id = id.to_string();
        match named_by(&id) {
            Some((name, noun)) => Self::Gone(format!("unknown {noun} {id}"), json!({ name: id })),
            None => Self::NotFound(format!("There is no {kind} {id}.")),
        }
    }

    /// The same with the call before its parameter, for whoever made several: `threads.search.limit: expected ...`.
    pub fn of_call(self, method: &str) -> Self {
        let Self::Invalid(message) = &self else { return self };
        let Some((field, Some(expected))) = field(message).filter(|(field, _)| !field.starts_with(method)) else {
            return self;
        };
        // These were always refused in their own way.
        match method.split_once('.') {
            Some(("projects", _)) if expected == "a boolean" => {
                Self::Because(format!("{method}.{message}"), json!({ "field": field, "expected": "true or false" }))
            }
            Some(("worktrees" | "storage", _)) if expected == "a boolean" => {
                Self::Wrong(format!("{method} {message}"), json!({ "field": field, "expected": expected }))
            }
            _ => Self::Wrong(format!("{method}.{message}"), json!({ "field": field, "expected": expected })),
        }
    }

    /// What says that a parameter is wrong, as a plain refusal.
    pub fn as_refusal(&self) -> Option<Self> {
        let Problem { code: code::INVALID_PARAMS, message, data } = self.problem() else { return None };
        Some(Self::Because(message, data.unwrap_or_default()))
    }

    /// What a client says it with in the language of its person, for what is kept beside its text.
    pub fn said(&self) -> Option<Value> {
        self.problem().data.filter(|data| data["says"].is_string())
    }

    /// For the few places that end the process on an error.
    pub fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Internal(error) => error,
            error => anyhow::anyhow!(error.problem().message),
        }
    }

    /// The same as its [problem](Self::problem), for the client that made the call.
    pub fn told(&self) -> Problem {
        let Problem { code, message, data } = self.problem();
        Problem { code, message: words::cut(&message, TOLD), data: data.map(short) }
    }

    pub fn problem(&self) -> Problem {
        let (code, message) = match self {
            Self::Refused(message) if field(message).is_some_and(|(_, expected)| expected.is_some()) => {
                (code::INVALID_PARAMS, message.as_str())
            }
            Self::Refused(message) | Self::Because(message, _) => (code::REFUSED, message.as_str()),
            Self::NotFound(message) | Self::Gone(message, _) => (code::NOT_FOUND, message.as_str()),
            Self::Unknown(method) => {
                let message = format!("unknown method {method}");
                return Problem { code: code::UNKNOWN_METHOD, message, data: Some(json!({ "method": method })) };
            }
            Self::Unauthorized(message) => (code::UNAUTHORIZED, message.as_str()),
            Self::Removed(proof) => {
                let message = "This device was removed. Pair it again.".into();
                return Problem { code: code::UNAUTHORIZED, message, data: Some(proof.clone()) };
            }
            Self::Ungrouped(proof) => {
                let message = "This machine belongs to no group.".into();
                return Problem { code: code::UNAVAILABLE, message, data: Some(proof.clone()) };
            }
            Self::Unheard => {
                let message = "This machine has not heard of this device yet. Its group tells it within seconds.";
                (code::UNAVAILABLE, message)
            }
            Self::Invalid(message) | Self::Wrong(message, _) => (code::INVALID_PARAMS, message.as_str()),
            Self::Unavailable(message) | Self::Away(message, _) => (code::UNAVAILABLE, message.as_str()),
            Self::Internal(error) if is_disk_full(error) => {
                let message = "The disk of this machine is full. Make some room, then try again.".into();
                return Problem { code: code::INTERNAL, message, data: Some(json!({ "says": "disk-full" })) };
            }
            Self::Internal(_) => (code::INTERNAL, "Something went wrong. Try again."),
        };
        let data = match self {
            Self::Because(_, data) | Self::Gone(_, data) | Self::Wrong(_, data) | Self::Away(_, data) => {
                Some(data.clone())
            }
            Self::Refused(message) | Self::Invalid(message) => named(message),
            _ => None,
        };
        Problem { code, message: message.into(), data }
    }
}

/// A value, each text in it cut where it is long.
fn short(value: Value) -> Value {
    match value {
        Value::String(text) => words::cut(&text, TOLD).into(),
        Value::Array(all) => all.into_iter().map(short).collect(),
        Value::Object(all) => all.into_iter().map(|(name, value)| (name, short(value))).collect(),
        value => value,
    }
}

/// Trying again changes nothing then, and the person can do something about it.
fn is_disk_full(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        let kind = cause.downcast_ref::<io::Error>().map(io::Error::kind);
        let code = cause.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code);
        matches!(kind, Some(ErrorKind::StorageFull | ErrorKind::QuotaExceeded)) || code == Some(ErrorCode::DiskFull)
    })
}

/// The parameter that a refusal is about, for a form to show it there, and what it takes when the refusal says so: what
/// comes before the first colon, or before what it must be, when that reads as the path of a value and not as a word of
/// a sentence.
fn field(message: &str) -> Option<(&str, Option<&str>)> {
    let end = [": ", MUST].iter().filter_map(|mark| message.find(mark)).min()?;
    let (path, rest) = message.split_at(end);
    let plain = path.starts_with(|first: char| first.is_ascii_lowercase())
        && path.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '[' | ']' | '_'));
    plain.then(|| (path, rest.strip_prefix(": expected ").or_else(|| rest.strip_prefix(MUST))))
}

/// The same, as a client reads it.
fn named(message: &str) -> Option<Value> {
    field(message).map(|(field, expected)| match expected {
        Some(expected) => json!({ "field": field, "expected": expected }),
        None => json!({ "field": field }),
    })
}

/// What is wrong with a value that does not read, from the words of whoever reads JSON.
pub fn misread(field: &str, reason: &str) -> String {
    let reason = reason.rsplit_once(" at line ").map_or(reason, |(reason, _)| reason);
    // One among the fields of others names itself.
    if self::field(reason).is_some_and(|(_, expected)| expected.is_some()) {
        return reason.into();
    }
    if let Some(name) = reason.strip_prefix("missing field `").and_then(|rest| rest.strip_suffix('`')) {
        let place = if field.is_empty() { name.to_owned() } else { format!("{field}.{name}") };
        return format!("{place}: expected a value");
    }
    match reason.split_once(", expected ") {
        Some((_, what)) => format!("{field} must be {}", kind(what)),
        None => format!("{field}: {reason}"),
    }
}

/// What a value has to be, in the words of a person rather than of this program.
fn kind(what: &str) -> String {
    match what {
        "u8" | "u16" | "u32" | "u64" | "usize" => "a whole number of 0 or more".into(),
        "i32" | "i64" => "a whole number".into(),
        "f32" | "f64" => "a number".into(),
        "a sequence" => "an array".into(),
        "a map" => "an object".into(),
        what if what.starts_with("struct ") || what.starts_with("internally tagged enum ") => "an object".into(),
        what => what.replace('`', ""),
    }
}

/// The parameter that holds such an id, and what the id is of.
fn named_by(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id.split_once('_')?.0 {
        "thr" => ("threadId", "thread"),
        "prj" => ("projectId", "project"),
        "acc" => ("accountId", "account"),
        "msg" => ("messageId", "message"),
        "trn" => ("turnId", "turn"),
        "req" => ("requestId", "request"),
        "qst" => ("questionId", "question"),
        "ses" => ("sessionId", "session"),
        "wfr" => ("runId", "run"),
        "cnl" | "dbt" => ("councilId", "council"),
        _ => return None,
    })
}

/// Leaves the function with [`Error::Refused`]: `refuse!("{name} is running.")`. With what a client acts on before it,
/// with [`Error::Because`]: `refuse!({ "field": "threadId" }, "{name} is running.")`.
macro_rules! refuse {
    ({ $($data:tt)+ }, $($text:tt)+) => {
        return Err($crate::error::Error::Because(format!($($text)+), serde_json::json!({ $($data)+ })))
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn a_full_disk_is_named_wherever_it_shows() {
        let said = |error: anyhow::Error| Error::from(error).said().map(|data| data["says"].clone());
        let store = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
        assert_eq!(said(store.into()), Some("disk-full".into()));
        let write = Err::<(), _>(io::Error::from(ErrorKind::StorageFull)).context("a copy");
        assert_eq!(said(write.unwrap_err()), Some("disk-full".into()));
        assert_eq!(said(io::Error::from(ErrorKind::NotFound).into()), None);
    }

    #[test]
    fn a_refusal_names_its_field_and_a_sentence_names_none() {
        let data = |error: Error| error.problem().data;
        let cases = [
            ("limit: expected 1 to 200", json!({ "field": "limit", "expected": "1 to 200" })),
            ("answers[1].optionIds: only one", json!({ "field": "answers[1].optionIds" })),
            ("enabled must be a boolean", json!({ "field": "enabled", "expected": "a boolean" })),
            ("The name must be short: 40 letters.", Value::Null),
            ("Not now: the machine sleeps.", Value::Null),
            ("the machine sleeps: wait", Value::Null),
            ("nothing", Value::Null),
        ];
        for (message, named) in cases {
            for error in [Error::Invalid(message.into()), Error::Refused(message.into())] {
                assert_eq!(data(error).unwrap_or_default(), named, "{message}");
            }
        }
        let code = |message: &str| Error::Refused(message.into()).problem().code;
        assert_eq!(
            [code("limit: expected 1 to 200"), code("enabled must be a boolean"), code("limit: 9 is over it")],
            [code::INVALID_PARAMS, code::INVALID_PARAMS, code::REFUSED]
        );
        let because = Error::Because("client.id: expected digits".into(), json!({ "field": "client" })).problem();
        assert_eq!((because.code, because.data), (code::REFUSED, Some(json!({ "field": "client" }))));
        let plain = Error::Refused("limit: expected 1 to 200".into()).as_refusal().unwrap().problem();
        assert_eq!(
            (plain.code, plain.data),
            (code::REFUSED, Some(json!({ "field": "limit", "expected": "1 to 200" })))
        );
        let of = |method: &str| Error::Invalid("enabled must be a boolean".into()).of_call(method).problem();
        let (project, scratch) = (of("projects.setWorktreeDefault"), of("storage.cleanup"));
        assert_eq!(project.message, "projects.setWorktreeDefault.enabled must be a boolean");
        assert_eq!((project.code, project.data.unwrap()["expected"].clone()), (code::REFUSED, json!("true or false")));
        assert_eq!(
            (scratch.code, &*scratch.message),
            (code::INVALID_PARAMS, "storage.cleanup enabled must be a boolean")
        );
        assert_eq!(data(Error::missing("conversation", "thr_x")), Some(json!({ "threadId": "thr_x" })));
        assert_eq!(data(Error::missing("file", "notes.md")), None);
    }

    #[test]
    fn a_value_that_does_not_read_says_what_it_takes() {
        let cases = [
            (
                "enabled",
                "invalid type: string \"yes\", expected a boolean at line 1 column 9",
                "enabled must be a boolean",
            ),
            ("", "missing field `threadId` at line 1 column 2", "threadId: expected a value"),
            ("open", "missing field `previous`", "open.previous: expected a value"),
            ("mode", "a proxy needs an address", "mode: a proxy needs an address"),
            ("mode", "unknown variant `x`, expected `a` or `b`", "mode must be a or b"),
            ("since.seq", "invalid value: integer `-1`, expected u64", "since.seq must be a whole number of 0 or more"),
            ("threads.get", "omitTools must be a boolean or 'running'", "omitTools must be a boolean or 'running'"),
        ];
        for (field, reason, said) in cases {
            assert_eq!(misread(field, reason), said);
        }
    }
}
