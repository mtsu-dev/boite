//! What runs for a desktop: the parts that make its screen, and the programs an agent started on it.

use super::{Desktop, alone, close, edit};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    token, words,
};
use anyhow::{bail, ensure};
use api::{
    ThreadId, Time,
    desktop::{Kind, Running},
};
use host::{Child, ChildId, Exit, Host, Left, Output, Spec};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, fs::File, io::Write as _, path::Path, slice::from_mut, time::Duration};
use tokio::time::timeout;

/// How long a part has to be ready.
const SOON: Duration = Duration::from_secs(15);
/// How long a program is watched before it is said to run: most of those that fail do so at once.
const A_MOMENT: Duration = Duration::from_secs(1);
/// How much is kept of what a program writes, from its start.
const KEPT: usize = 1 << 20;
/// How many programs a desktop remembers.
const MOST: usize = 32;

#[derive(Clone, Serialize, Deserialize)]
pub struct Program {
    pub child: ChildId,
    pub app: Running,
}

impl Program {
    /// Goes on where the last core stopped.
    pub fn again(&self, child: Child) -> Followed {
        let log = File::options().append(true).open(&self.app.log);
        let left =
            log.as_ref().ok().and_then(|log| log.metadata().ok()).map_or(0, |log| KEPT - KEPT.min(log.len() as usize));
        Followed { child, log: log.ok(), left }
    }
}

impl Desktop {
    /// The oldest that ended is forgotten for it.
    pub fn add(&mut self, program: Program) {
        self.programs.push(program);
        let ended = |program: &Program| program.app.exit_code.is_some();
        while self.programs.len() > MOST
            && let Some(at) = self.programs.iter().position(ended)
        {
            self.older.push(self.programs.remove(at).child);
        }
    }
}

/// A program that runs, and the file that takes what it writes.
pub struct Followed {
    child: Child,
    log: Option<File>,
    left: usize,
}

impl Followed {
    /// How it ended, once it did.
    async fn end(&mut self) -> i32 {
        loop {
            match self.child.next().await {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    self.keep(&bytes);
                    self.child.ack(at + bytes.len() as u64);
                }
                Output::Errors(bytes) => self.keep(&bytes),
                // As a shell says it.
                Output::Exited(Exit { code, signal }) => {
                    return code.or(signal.map(|signal| 128 + signal)).unwrap_or(-1);
                }
                Output::Lost(_) => return -1,
            }
        }
    }

    fn keep(&mut self, bytes: &[u8]) {
        let kept = &bytes[..bytes.len().min(self.left)];
        self.left -= kept.len();
        if let Some(log) = &mut self.log
            && log.write_all(kept).is_err()
        {
            self.log = None;
        }
    }
}

/// Starts a program on a desktop, and gives what follows it unless it has ended already.
pub async fn start(
    app: &'static App,
    thread: ThreadId,
    desktop: &Desktop,
    words: Vec<String>,
    cwd: &Path,
) -> Result<(Program, Option<Followed>)> {
    let started_at = Time::now();
    let child = Host::new_child()?;
    let logs = desktop.folder(app).join("logs");
    host::private_folder(&logs)?;
    let log = logs.join(format!("{}-{}.log", started_at.0, token::id::<6>("")));
    let file = host::private_file(&log)?;
    let command = words::start(&words.join(" "), 200);
    let mut words = words.into_iter();
    let name = words.next().unwrap_or_default();
    // The one inside, where a program is a folder.
    let opens = host::desktop::app(&name);
    let its = opens.clone().unwrap_or_else(|| name.clone());
    let mut args = words.collect();
    if desktop.kind != Kind::X11 {
        args = alone::apart(&its, args, &desktop.folder(app), || others(desktop))?;
    }
    let (program, args) = if desktop.kind == Kind::Windows || opens.is_some() {
        let on = ["desktop-run".into(), desktop.display.clone(), its];
        (String::new(), on.into_iter().chain(args).collect())
    } else {
        (its, args)
    };
    // On that of the person it is there to be seen.
    let agent = (desktop.kind != Kind::Session).then(|| thread.to_string());
    let (env, cwd) = (env(&desktop.env), cwd.to_string_lossy().into_owned());
    // A launcher ends once its window is there.
    let spec = Spec { program, args, env, cwd, agent, left: Left::GoesOn, ..Spec::default() };
    let mut followed = Followed { child: app.host.spawn(child, spec), log: Some(file), left: KEPT };
    // Whether it could be started is the first thing it says.
    let mut pid = match followed.child.next().await {
        Output::Started { pid } => pid,
        Output::Lost(why) => refuse!(
            { "says": "program-refused", "name": name, "why": why },
            "{name} did not start: {why}."
        ),
        other => return Err(anyhow::anyhow!("{name} said {other:?} before it started").into()),
    };
    followed.child.close_input();
    if opens.is_some() {
        // It is not the process that opens it, and says so.
        let opened = ready(from_mut(&mut followed.child), &name, |line| line.parse().ok()).await;
        pid = opened.map_err(|error| {
            app.host.discard(child);
            Error::Because(
                format!("{name} did not start: {error:#}."),
                json!({ "says": "program-failed", "name": name, "error": format!("{error:#}") }),
            )
        })?;
    }
    let exit_code = timeout(A_MOMENT, followed.end()).await.ok();
    let program = Program { child, app: Running { pid, command, started_at, exit_code, log } };
    Ok((program, exit_code.is_none().then_some(followed)))
}

/// The programs of this machine that were not started on this desktop.
fn others(desktop: &Desktop) -> Vec<String> {
    let all = host::desktop::programs();
    let running = desktop.programs.iter().map(|program| &program.app).filter(|app| app.exit_code.is_none());
    let own = host::desktop::below(running.map(|app| app.pid).collect(), &all);
    all.into_iter().filter(|(pid, ..)| !own.contains(pid)).map(|(.., program)| program).collect()
}

/// What a process of a desktop is told of it.
pub fn env(env: &BTreeMap<String, String>) -> Vec<(String, Option<String>)> {
    env.iter().map(|(name, value)| (name.clone(), Some(value.clone()).filter(|value| !value.is_empty()))).collect()
}

/// Waits for a program to end, to say so on its desktop.
pub fn follow(app: &'static App, thread: ThreadId, desktop: &str, mut followed: Followed) {
    let (desktop, child) = (desktop.to_string(), followed.child.id);
    // Held, or it could end before it is on the list.
    let mut all = app.desktops.followed.lock();
    let task = host::task::spawn(async move {
        let code = followed.end().await;
        let ended = edit(app, thread, &desktop, |desktop| {
            let ended = desktop.programs.iter_mut().find(|program| program.child == child);
            ended.into_iter().for_each(|program| program.app.exit_code = Some(code));
        });
        if let Err(error) = ended {
            log!("{thread}: a program of its desktop ended with {code}, which is not known: {error:?}");
        }
        // The host still has it: what it left there ends with the desktop.
        app.desktops.followed.lock().remove(&child);
    });
    all.insert(child, task);
}

/// Follows a part of a desktop, which ends with it.
pub fn hold(app: &'static App, thread: ThreadId, desktop: &str, part: Child) {
    let (desktop, child) = (desktop.to_string(), part.id);
    let mut all = app.desktops.followed.lock();
    let task = host::task::spawn(async move {
        let mut part = Followed { child: part, log: None, left: 0 };
        part.end().await;
        part.child.forget();
        app.desktops.followed.lock().remove(&child);
        if let Err(error) = app.write(|tx| close(tx, thread, |known| known.id == desktop)) {
            log!("{thread}: its desktop lost a part and is still known: {error:?}");
        }
    });
    all.insert(child, task);
}

/// Waits for the last of `parts` to print a line that `is_it` knows: it is ready.
pub async fn ready<T>(parts: &mut [Child], name: &str, is_it: impl Fn(&str) -> Option<T>) -> anyhow::Result<T> {
    let Some(part) = parts.last_mut() else { bail!("{name} is not there") };
    let (mut text, mut errors) = (String::new(), String::new());
    let line = async {
        loop {
            match part.next().await {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    text += &String::from_utf8_lossy(&bytes);
                    part.ack(at + bytes.len() as u64);
                    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
                    if let Some(found) = whole.lines().find_map(&is_it) {
                        return Ok(found);
                    }
                    ensure!(text.len() < KEPT, "{name} says a lot, and not that it is ready");
                }
                Output::Errors(bytes) => errors += &String::from_utf8_lossy(&bytes),
                Output::Exited(_) => {
                    bail!("{name} ended at once: {}", errors.trim().lines().last().unwrap_or("it said nothing"))
                }
                Output::Lost(why) => bail!("{name}: {why}"),
            }
        }
    };
    timeout(SOON, line).await.unwrap_or_else(|_| bail!("{name} was not ready after {} s", SOON.as_secs()))
}
