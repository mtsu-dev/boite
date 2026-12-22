//! The shells a person opens beside a conversation, and the commands they run from its composer.

use crate::{
    AccountId, Audience, Done, MessageId, OWNER, ThreadId,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::{fmt, str::FromStr};

/// The most shells a conversation has at once.
pub const MOST: u8 = 16;

/// A shell: `terminal:<thread>` for the first of a conversation, `terminal:<thread>:term-2` for the next, up to 16, and
/// `login:<account>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalId {
    /// One beside a conversation, whose first is 1.
    Beside(ThreadId, u8),
    /// The one an account signs in from.
    SignIn(AccountId),
}

impl TerminalId {
    /// `key` is what a client names the shells after the first by: `term-2`.
    pub fn of(thread: ThreadId, key: Option<&str>) -> Result<Self, String> {
        let Some(key) = key else { return Ok(Self::Beside(thread, 1)) };
        let number = key.strip_prefix("term-").and_then(|number| number.parse().ok());
        match number.filter(|number| (2..=MOST).contains(number)) {
            Some(number) => Ok(Self::Beside(thread, number)),
            None => Err(format!("terminalId must be term-2 to term-{MOST}, not {key:?}")),
        }
    }

    pub fn key(self) -> Option<String> {
        match self {
            Self::Beside(_, number @ 2..) => Some(format!("term-{number}")),
            _ => None,
        }
    }

    pub fn thread(self) -> Option<ThreadId> {
        match self {
            Self::Beside(thread, _) => Some(thread),
            Self::SignIn(_) => None,
        }
    }
}

impl fmt::Display for TerminalId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Beside(thread, _) => write!(f, "terminal:{thread}")?,
            Self::SignIn(account) => write!(f, "login:{account}")?,
        }
        self.key().map_or(Ok(()), |key| write!(f, ":{key}"))
    }
}

impl FromStr for TerminalId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if let Some(account) = text.strip_prefix("login:") {
            return Ok(Self::SignIn(account.parse()?));
        }
        let name = text.strip_prefix("terminal:").ok_or_else(|| format!("no terminal is called {text:?}"))?;
        let (thread, key) = name.split_once(':').map_or((name, None), |(thread, key)| (thread, Some(key)));
        Self::of(thread.parse()?, key)
    }
}

impl Serialize for TerminalId {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TerminalId {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

/// A shell that runs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terminal {
    pub id: TerminalId,
    /// Absent for the first of a conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub terminal_id: Option<String>,
    /// Where it started.
    pub cwd: String,
}

/// A shell as a client that attaches to it draws it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalState {
    pub id: TerminalId,
    pub cwd: String,
    /// The end of what it printed.
    pub output: String,
    /// How far that goes. The events after it have a larger one.
    pub sequence: u64,
    /// Only where ConPTY runs it, which wraps lines by itself.
    #[serde(default, skip_serializing_if = "none")]
    pub windows_pty: Option<WindowsPty>,
    pub shell: Shell,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsPty {
    pub build_number: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shell {
    /// Its program, without `.exe`.
    pub name: String,
    pub kind: ShellKind,
    /// Whether it marks each prompt and each command (OSC 133).
    pub integrated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShellKind {
    Powershell,
    Cmd,
    Posix,
}

methods! {
    List = "terminals.list" (ListParams) -> Vec<Terminal>, OWNER;
    /// Attaches to a shell, and starts it when it does not run.
    Open = "terminals.open" (OpenParams) -> TerminalState, OWNER;
    Write = "terminals.write" (WriteParams) -> Done, OWNER;
    Resize = "terminals.resize" (ResizeParams) -> Done, OWNER;
    /// Ends a shell and everything it started.
    Close = "terminals.close" (TerminalParams) -> Done, OWNER;
    /// The commands its history file has, the last first.
    History = "terminals.history" (TerminalParams) -> HistoryAnswer, OWNER;
    /// Runs one command for the person. What it printed becomes a message.
    Run = "terminals.run" (RunParams) -> RunAnswer, OWNER;
    RunStop = "terminals.runStop" (RunStopParams) -> RunStopAnswer, OWNER;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParams {
    pub thread_id: ThreadId,
    pub cols: u16,
    pub rows: u16,
    #[serde(default, skip_serializing_if = "none")]
    pub terminal_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct TerminalParams {
    pub id: TerminalId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WriteParams {
    pub id: TerminalId,
    pub data: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ResizeParams {
    pub id: TerminalId,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryAnswer {
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    pub thread_id: ThreadId,
    pub command: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunAnswer {
    pub run_id: String,
    /// The message that will say how it went.
    pub message_id: MessageId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStopParams {
    pub thread_id: ThreadId,
    pub run_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RunStopAnswer {
    /// `false` when it had already ended.
    pub stopped: bool,
}

events! {
    Printed = "terminal.output", |event| Audience::Terminal(event.id), OWNER;
    Exited = "terminal.exited", |event| Audience::Terminal(event.id), OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Printed {
    pub id: TerminalId,
    pub data: String,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exited {
    pub id: TerminalId,
    pub exit_code: Option<i32>,
}
