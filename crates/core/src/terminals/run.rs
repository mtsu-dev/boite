//! One command a person runs from the composer, with no terminal. What it printed becomes a message.

use super::{place, shell};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    messages,
    router::Routes,
    secrets::mask::{Known, Mask},
    store::Tx,
    turns, words,
};
use api::{
    MessageId, Stopped, ThreadId, Time,
    messages::{Completed, Head, MessageState, Part, Role, Tool, ToolStatus, UserRun},
    terminals::{Run, RunAnswer, RunParams, RunStop, RunStopParams, ShellKind},
    threads::Thread,
};
use host::{Child, Host, Left, Output, Spec};
use parking_lot::Mutex;
use serde_json::json;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{sync::Notify, time::sleep};

const LONGEST: usize = 8 << 10;
const MOST: usize = 4;
const PATIENCE: Duration = Duration::from_secs(600);
/// What is kept of what a command printed, from its end.
const KEPT: usize = 64 << 10;

/// The commands that run, by their id, and what stops each.
#[derive(Default)]
pub struct Runs(Mutex<HashMap<String, (ThreadId, Arc<Notify>)>>);

impl Runs {
    pub fn stop_all(&self, thread: ThreadId) {
        self.0.lock().values().filter(|(of, _)| *of == thread).for_each(|(_, stop)| stop.notify_one());
    }
}

/// A command that is over.
struct Ran {
    thread_id: ThreadId,
    message_id: MessageId,
    command: String,
    started: Time,
    outcome: Outcome,
}

/// How a command went.
#[derive(Default)]
struct Outcome {
    printed: String,
    /// The start of a character.
    fresh: Vec<u8>,
    mask: Mask,
    omitted: u64,
    exit_code: Option<i32>,
    stopped: Option<&'static str>,
}

pub fn routes(routes: &mut Routes) {
    routes.write::<Run>(run);
    routes.write::<RunStop>(|tx, RunStopParams { thread_id, run_id }| {
        let runs = tx.app.terminals.runs.0.lock();
        let run = runs.get(&run_id).filter(|(thread, _)| *thread == thread_id);
        run.inspect(|(_, stop)| stop.notify_one());
        Ok(Stopped { stopped: run.is_some(), pending: None })
    });
}

fn run(tx: &mut Tx, RunParams { thread_id, command }: RunParams) -> Result<RunAnswer> {
    let command = command.trim().to_string();
    if command.is_empty() {
        return Err(Error::Invalid("command: expected a command line".into()));
    }
    if command.encode_utf16().count() > LONGEST || command.contains('\0') {
        return Err(Error::Invalid(format!("command: expected at most {LONGEST} characters and no NUL")));
    }
    let cwd = place(tx, thread_id)?;
    if turns::last(tx, thread_id)?.is_none() {
        refuse!({ "threadId": thread_id }, "A command needs a thread with a turn: send a first message.");
    }
    let message_id = MessageId::new();
    let run_id = format!("run-{message_id}");
    let stop = Arc::new(Notify::new());
    {
        let mut runs = tx.app.terminals.runs.0.lock();
        if runs.values().filter(|(thread, _)| *thread == thread_id).count() >= MOST {
            let expected = format!("fewer than {MOST}");
            refuse!(
                { "says": "commands-full", "max": MOST, "threadId": thread_id, "field": "running", "expected": expected },
                "A conversation runs at most {MOST} commands at once. Stop one first."
            );
        }
        runs.insert(run_id.clone(), (thread_id, stop.clone()));
    }
    let id = run_id.clone();
    // A server that it leaves in the background shows what it prints, until somebody stops it.
    let left = Left::IsWaitedFor;
    let spec = Spec { cwd, env: shell::around(tx.app, Some(thread_id))?, left, ..spec(&command) };
    tx.then(move |app| {
        host::task::spawn(async move {
            let started = Time::now();
            let outcome = follow(app, spec, &stop).await;
            app.terminals.runs.0.lock().remove(&id);
            let ran = Ran { thread_id, message_id, command, started, outcome };
            if let Err(error) = app.write(|tx| tell(tx, ran)) {
                log!("{thread_id}: what a command printed is lost: {error:?}");
            }
        });
    });
    Ok(RunAnswer { run_id, message_id })
}

pub fn spec(command: &str) -> Spec {
    let (program, mut args, _, kind) = shell::found();
    let before: &[&str] = match kind {
        ShellKind::Posix => &["-c"],
        ShellKind::Powershell => &["-NonInteractive", "-Command"],
        ShellKind::Cmd => &["/d", "/s", "/c"],
    };
    // PowerShell prints in the code page of the machine else, which has few letters. A line of its own, so that what it
    // says of the command shows nothing of ours.
    let first = if kind == ShellKind::Powershell { "[Console]::OutputEncoding = [Text.Encoding]::UTF8\n" } else { "" };
    args.extend(before.iter().map(ToString::to_string).chain([format!("{first}{command}")]));
    Spec { program: program.to_string_lossy().into_owned(), args, ..Spec::default() }
}

async fn follow(app: &App, spec: Spec, stop: &Notify) -> Outcome {
    let mut outcome = Outcome::default();
    let mut child: Child = match Host::new_child() {
        Ok(id) => app.host.spawn(id, spec),
        Err(error) => return Outcome { printed: error.to_string(), ..outcome },
    };
    child.close_input();
    let late = sleep(PATIENCE);
    tokio::pin!(late);
    loop {
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    outcome.keep(&app.secrets.known, &bytes);
                    child.ack(at + bytes.len() as u64);
                }
                Output::Errors(bytes) => outcome.keep(&app.secrets.known, &bytes),
                Output::Exited(exit) => {
                    outcome.exit_code = exit.code.filter(|_| outcome.stopped.is_none());
                    child.forget();
                    return outcome;
                }
                Output::Lost(why) => {
                    outcome.keep(&app.secrets.known, why.as_bytes());
                    return outcome;
                }
            },
            () = stop.notified(), if outcome.stopped.is_none() => {
                outcome.stopped = Some("user");
                child.kill(Duration::from_secs(2));
            }
            () = &mut late, if outcome.stopped.is_none() => {
                outcome.stopped = Some("timeout");
                child.kill(Duration::from_secs(2));
            }
        }
    }
}

impl Outcome {
    fn keep(&mut self, known: &Known, bytes: &[u8]) {
        self.fresh.extend_from_slice(bytes);
        self.printed += &self.mask.over(known, super::text(&mut self.fresh));
        self.omitted += words::keep_end(&mut self.printed, KEPT) as u64;
    }
}

/// Tells what a command printed, below what was said while it ran. One that was put away hears no more.
fn tell(tx: &mut Tx, Ran { thread_id, message_id, command, started, mut outcome }: Ran) -> Result<()> {
    let is_there = tx.find::<Thread>(thread_id)?.is_some_and(|thread| !thread.archived);
    let Some(turn) = turns::last(tx, thread_id)?.filter(|_| is_there) else { return Ok(()) };
    let known = &tx.app.secrets.known;
    outcome.printed += &outcome.mask.rest(known);
    let tool = Tool {
        tool_id: format!("user-{message_id}"),
        name: "Bash".into(),
        input: json!({ "command": known.over(&command) }),
        output: Some(plain(&outcome.printed)),
        status: if outcome.exit_code == Some(0) { ToolStatus::Done } else { ToolStatus::Error },
        exit_code: outcome.exit_code,
        started_at: Some(started),
        finished_at: Some(tx.now),
        user_run: Some(UserRun {
            stopped: outcome.stopped.map(String::from),
            omitted: Some(outcome.omitted).filter(|omitted| *omitted > 0),
        }),
        ..Tool::default()
    };
    let (turn_id, role, state) = (turn.id, Role::System, MessageState::Complete);
    let head = Head { id: message_id, thread_id, turn_id, role, state, created_at: tx.now };
    let completed = Completed { thread_id, message_id, state };
    messages::add(tx, head, &[Part::Tool(tool)])?;
    tx.emit(&completed);
    Ok(())
}

/// The text a terminal would be left with: no colours, and of a line that was written over, the last version.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\x1b' => match rest.next() {
                Some('[') => drop(rest.find(|c| ('@'..='~').contains(c))),
                // A title ends with a bell, or with an escape and a backslash.
                Some(']') if rest.find(|c| matches!(c, '\x07' | '\x1b')) == Some('\x1b') => drop(rest.next()),
                _ => {}
            },
            '\r' if rest.peek().is_some_and(|next| !matches!(next, '\n' | '\r')) => {
                out.truncate(out.rfind('\n').map_or(0, |end| end + 1));
            }
            '\r' => {}
            '\n' | '\t' => out.push(c),
            _ if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_terminal_would_show() {
        assert_eq!(plain("\x1b[1;32mok\x1b[0m\r\n10%\r20%\r\r\nend\x1b]0;title\x1b\\."), "ok\n20%\nend.");
    }
}
