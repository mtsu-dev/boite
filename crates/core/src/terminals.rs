//! The shells a person opens beside a conversation. Each is a child of the host, so it outlives this core, and a task
//! here that passes on what it prints.

mod run;
mod shell;

pub use run::spec as command;

use crate::{
    App,
    accounts::logins,
    error::{Error, Result, refuse},
    hub::ClientId,
    moves,
    router::{Ctx, Routes},
    secrets::mask::Mask,
    store::{Db, Row, Tx, View},
    words,
};
use api::{
    AccountId, Audience, DONE, Done, ThreadId,
    accounts::SignInTerminalParams,
    terminals::{
        Close, Exited, History, HistoryAnswer, List, Open, OpenParams, Printed, Resize, Shell, Terminal, TerminalId,
        TerminalParams, TerminalState, WindowsPty, Write,
    },
    threads::{Thread, ThreadParams},
};
use host::{Child, ChildId, Host, Output, Size, Spec, Status};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, mem, path::Path, time::Duration};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::{Instant, sleep_until, timeout},
};

/// What is kept of what a shell printed, here and in the host, for whoever attaches next.
const KEPT: usize = 256 << 10;
/// A shell that prints a lot is passed on this often.
const PACE: Duration = Duration::from_millis(16);
/// What may be the start of a key is kept back for as long as this.
const LULL: Duration = Duration::from_millis(100);
/// A shell says where its history is when it starts, or never.
const SOON: u64 = 64 << 10;

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(list);
    routes.open::<Open>(open, |view, asked| state(view, named(&asked)?));
    // In no change of the journal: whoever holds the list of shells may be waiting for one.
    routes.open::<Write>(|app, _, asked| app.terminals.ask(asked.id, Ask::Write(asked.data.clone())), |_, _| Ok(DONE));
    routes.open::<Resize>(
        |app, _, asked| app.terminals.ask(asked.id, Ask::Resize(size(asked.cols, asked.rows)?)),
        |_, _| Ok(DONE),
    );
    routes.call::<Close, _>(close);
    routes.call::<History, _>(history);
    run::routes(routes);
}

/// What runs now.
#[derive(Default)]
pub struct Terminals {
    shells: Mutex<HashMap<TerminalId, Running>>,
    runs: run::Runs,
}

impl Terminals {
    pub fn are_closed(&self) -> bool {
        self.shells.lock().is_empty()
    }

    /// Whether a shell of a conversation runs.
    pub fn has_any(&self, thread: ThreadId) -> bool {
        self.shells.lock().keys().any(|id| id.thread() == Some(thread))
    }
}

struct Running {
    asks: UnboundedSender<Ask>,
    /// The end of what it printed, and how much that was in all.
    screen: String,
    printed: u64,
    /// The journal knows where its history is.
    placed: bool,
    closing: bool,
    /// Nobody wants what it was for any more.
    cancelled: bool,
}

enum Ask {
    Write(String),
    Resize(Size),
    Close,
}

/// A shell that runs, for the core that comes next.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(flatten)]
    terminal: Terminal,
    #[serde(default, skip_serializing_if = "api::none")]
    thread_id: Option<ThreadId>,
    child: ChildId,
    shell: Shell,
    /// The file it keeps its commands in, once it said so.
    #[serde(default)]
    history: Option<String>,
}

impl Row for Saved {
    const TABLE: &'static str = "terminals";
    const NAME: &'static str = "terminal";
    type Id = TerminalId;

    fn id(&self) -> TerminalId {
        self.terminal.id
    }
}

impl Terminals {
    fn ask(&self, id: TerminalId, ask: Ask) -> Result<()> {
        let shells = self.shells.lock();
        let shell = shells.get(&id).ok_or_else(|| Error::missing("terminal", id))?;
        // One that is ending hears nothing more, which its clients are about to be told.
        let _ = shell.asks.send(ask);
        Ok(())
    }
}

/// The shells in which a person signs an account in.
pub fn signing_in(view: &View) -> Result<Vec<(ChildId, AccountId)>> {
    let account = |saved: Saved| match saved.terminal.id {
        TerminalId::SignIn(account) => Some((saved.child, account)),
        TerminalId::Beside(..) => None,
    };
    Ok(view.rows::<Saved>("", [])?.into_iter().filter_map(account).collect())
}

fn list(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Terminal>> {
    let saved = view.rows::<Saved>("WHERE thread = ?1 ORDER BY rowid", [thread_id])?;
    Ok(saved.into_iter().map(|saved| saved.terminal).collect())
}

fn named(asked: &OpenParams) -> Result<TerminalId> {
    TerminalId::of(asked.thread_id, asked.terminal_id.as_deref()).map_err(Error::Invalid)
}

fn size(cols: u16, rows: u16) -> Result<Size> {
    if !(2..=1000).contains(&cols) || !(1..=500).contains(&rows) {
        return Err(Error::Invalid(format!("a terminal cannot be {cols} by {rows}")));
    }
    Ok(Size { cols, rows })
}

fn open(app: &'static App, client: ClientId, asked: &OpenParams) -> Result<()> {
    let size = size(asked.cols, asked.rows)?;
    attach(app, client, named(asked)?, size, || {
        let (spec, shell) = shell::spec(app, size, Some(asked.thread_id))?;
        Ok((Spec { cwd: app.read(|view| place(view, asked.thread_id))?, ..spec }, shell))
    })
}

/// Attaches a client to the shell an account signs in from.
pub fn sign_in(app: &'static App, client: ClientId, asked: &SignInTerminalParams) -> Result<()> {
    let size = size(asked.cols, asked.rows)?;
    attach(app, client, TerminalId::SignIn(asked.account_id), size, || {
        let (first, env, cwd) = logins::in_terminal(app, asked.account_id)?;
        let (mut spec, shell) = shell::after(app, size, first)?;
        spec.env.extend(env);
        Ok((Spec { cwd, ..spec }, shell))
    })
}

/// Attaches a client to a shell, which is started when it does not run.
fn attach(
    app: &'static App,
    client: ClientId,
    id: TerminalId,
    size: Size,
    start: impl FnOnce() -> Result<(Spec, Shell)>,
) -> Result<()> {
    let mut shells = app.terminals.shells.lock();
    match shells.get(&id) {
        Some(shell) if shell.closing => refuse!("This terminal is still closing. Open it again in a moment."),
        Some(shell) => drop(shell.asks.send(Ask::Resize(size))),
        None => {
            let (spec, shell) = start()?;
            let child = Host::new_child()?;
            // The journal knows the shell before there is one, so no core can lose sight of it.
            let terminal = Terminal { id, terminal_id: id.key(), cwd: spec.cwd.clone() };
            app.write(|tx| tx.put(&Saved { terminal, thread_id: id.thread(), child, shell, history: None }))?;
            let child = app.host.spawn(child, spec);
            shells.insert(id, follow(app, id, child));
        }
    }
    app.hub.lock().watch(client, Audience::Terminal(id));
    Ok(())
}

/// Where the shells of a conversation start.
fn place(db: &Db, thread: ThreadId) -> Result<String> {
    let thread = db.get::<Thread>(thread)?;
    if thread.archived {
        refuse!(
            { "threadId": thread.id, "field": "archived", "expected": false },
            "This conversation is archived. Restore it to use its terminals."
        );
    }
    moves::refuse_locked(&thread)?;
    if !Path::new(&thread.cwd).is_dir() {
        refuse!("The working directory {} does not exist any more.", thread.cwd);
    }
    Ok(thread.cwd)
}

pub fn is_open(app: &App, id: TerminalId) -> bool {
    app.terminals.shells.lock().contains_key(&id)
}

pub fn state(view: &View, id: TerminalId) -> Result<TerminalState> {
    // The shell before the view was taken is the same one, or it is gone.
    let Saved { terminal, shell, .. } = view.get(id)?;
    let shells = view.app.terminals.shells.lock();
    let running = shells.get(&id).ok_or_else(|| Error::missing("terminal", id))?;
    Ok(TerminalState {
        id,
        cwd: terminal.cwd,
        output: running.screen.clone(),
        sequence: running.printed,
        windows_pty: host::conpty().map(|build_number| WindowsPty { build_number }),
        shell,
    })
}

/// Takes back the shells the last core left. Gives the children that are none.
pub fn recover(app: &'static App, survivors: Vec<Status>) -> Result<Vec<Status>> {
    let saved = app.read(|view| view.rows::<Saved>("", []))?;
    let (shells, rest): (Vec<_>, _) =
        survivors.into_iter().partition(|status| saved.iter().any(|saved| saved.child == status.child));
    for Saved { terminal: Terminal { id, .. }, child, .. } in saved {
        match shells.iter().find(|status| status.child == child) {
            // What the host still has of it is its screen.
            Some(status) => {
                let child = app.host.adopt(child, 0, status.received);
                app.terminals.shells.lock().insert(id, follow(app, id, child));
            }
            None => drop(app.write(|tx| tx.remove::<Saved>(id))?),
        }
    }
    Ok(rest)
}

/// Starts the task of a shell. Whoever calls this holds the list, which the task needs to say anything.
fn follow(app: &'static App, id: TerminalId, child: Child) -> Running {
    let (asks, asked) = unbounded_channel();
    tokio::spawn(async move {
        let exit_code = serve(app, id, child, asked).await;
        let mut shells = app.terminals.shells.lock();
        if let Err(error) = app.write(|tx| tx.remove::<Saved>(id)) {
            crate::error::log!("{id}: could not be forgotten: {error:?}");
        }
        let cancelled = shells.remove(&id).is_some_and(|shell| shell.cancelled);
        app.hub.lock().emit(&Exited { id, exit_code });
        drop(shells);
        if let TerminalId::SignIn(account) = id {
            logins::left_terminal(app, account, cancelled);
        }
        app.providers.ended.notify_waiters();
    });
    Running { asks, screen: String::new(), printed: 0, placed: false, closing: false, cancelled: false }
}

/// Passes on what a shell prints and what is typed, until it ends.
async fn serve(app: &'static App, id: TerminalId, mut child: Child, mut asks: UnboundedReceiver<Ask>) -> Option<i32> {
    let (mut fresh, mut end, mut due) = (vec![], 0, None);
    let (mut mask, known) = (Mask::default(), &app.secrets.known);
    let mut passed = Instant::now() - PACE;
    loop {
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    fresh.extend_from_slice(&bytes);
                    end = at + bytes.len() as u64;
                    // The first of it goes at once: a person waits for the echo of what they type.
                    due = Some(due.map_or(passed + PACE, |due: Instant| due.min(passed + PACE)));
                }
                Output::Errors(bytes) => fresh.extend_from_slice(&bytes),
                Output::Exited(exit) => {
                    print(app, id, &(mask.over(known, text(&mut fresh)) + &mask.rest(known)), end);
                    return exit.code;
                }
                Output::Lost(why) => {
                    let last = mask.over(known, text(&mut fresh)) + &mask.rest(known);
                    print(app, id, &format!("{last}{why}\r\n"), end);
                    return None;
                }
            },
            () = sleep_until(due.unwrap_or(passed)), if due.is_some() => {
                // Kept back in vain: a person typed how a key begins, and waits to see it.
                let data = if fresh.is_empty() { mask.rest(known) } else { mask.over(known, text(&mut fresh)) };
                passed = Instant::now();
                due = mask.holds().then(|| passed + LULL);
                print(app, id, &data, end);
                // The rest stays in the host, for the next core.
                child.ack(end.saturating_sub(KEPT as u64));
            }
            Some(ask) = asks.recv() => match ask {
                Ask::Write(data) => child.write(data),
                Ask::Resize(size) => child.resize(size),
                Ask::Close => child.kill(Duration::from_secs(2)),
            },
        }
    }
}

/// What is whole of `bytes`. A character of which only the start came waits for the rest.
fn text(bytes: &mut Vec<u8>) -> String {
    let started = |last: &[u8]| str::from_utf8(last).is_err_and(|error| error.error_len().is_none());
    let last = bytes.utf8_chunks().last().map_or(&[][..], |chunk| chunk.invalid());
    let rest = bytes.split_off(bytes.len() - if started(last) { last.len() } else { 0 });
    String::from_utf8_lossy(&mem::replace(bytes, rest)).into_owned()
}

fn print(app: &'static App, id: TerminalId, data: &str, end: u64) {
    let mut shells = app.terminals.shells.lock();
    let Some(shell) = shells.get_mut(&id).filter(|_| !data.is_empty()) else { return };
    shell.screen += data;
    // Every piece moves it, so that a client tells the new ones from those it has.
    shell.printed = end.max(shell.printed + 1);
    if !shell.placed
        && shell.printed <= SOON
        && let Some(file) = shell::history_file(&shell.screen).map(String::from)
    {
        shell.placed = true;
        let saved = app.write(|tx| tx.edit(id, |saved: &mut Saved| saved.history = Some(file)));
        if let Err(error) = saved {
            crate::error::log!("{id}: its history has no place: {error:?}");
        }
    }
    if shell.screen.len() > 2 * KEPT {
        words::keep_end(&mut shell.screen, KEPT);
        let line = shell.screen.find('\n').map_or(0, |end| end + 1);
        shell.screen.drain(..line);
    }
    app.hub.lock().emit(&Printed { id, data: data.into(), sequence: shell.printed });
}

async fn close(Ctx { app, client, .. }: Ctx, TerminalParams { id }: TerminalParams) -> Result<Done> {
    // Whoever closes it is not told that it ended.
    app.hub.lock().unwatch(client, Audience::Terminal(id));
    end(app, id).await
}

/// Ends the shell of a sign-in that nobody wants any more, if it runs, and waits until it is over.
pub async fn cancel(app: &App, id: TerminalId) -> Result<Done> {
    if let Some(shell) = app.terminals.shells.lock().get_mut(&id) {
        shell.cancelled = true;
    }
    end(app, id).await
}

async fn end(app: &App, id: TerminalId) -> Result<Done> {
    let ends = {
        let mut shells = app.terminals.shells.lock();
        let Some(shell) = shells.get_mut(&id) else { return Ok(DONE) };
        shell.closing = true;
        let _ = shell.asks.send(Ask::Close);
        shell.asks.clone()
    };
    if timeout(Duration::from_secs(5), ends.closed()).await.is_err() {
        refuse!("The terminal does not end.");
    }
    Ok(DONE)
}

/// Ends the shells and the commands of a conversation that is put away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        app.terminals.runs.stop_all(thread);
        for (_, shell) in app.terminals.shells.lock().iter_mut().filter(|(id, _)| id.thread() == Some(thread)) {
            shell.closing = true;
            let _ = shell.asks.send(Ask::Close);
        }
    });
}

async fn history(Ctx { app, .. }: Ctx, TerminalParams { id }: TerminalParams) -> Result<HistoryAnswer> {
    let saved = app.read(|view| view.get::<Saved>(id))?;
    let file = saved.history.map(Into::into).or_else(|| shell::usual_history(&saved.shell));
    Ok(HistoryAnswer { commands: file.map(|file| shell::history(&file, saved.shell.kind)).unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_in_two_pieces_is_shown_once_it_is_whole() {
        let mut bytes = b"a\xffb\xc3".to_vec();
        assert_eq!((text(&mut bytes), bytes.len()), ("a\u{fffd}b".into(), 1));
        bytes.push(0xa9);
        assert_eq!((text(&mut bytes), bytes.len()), ("\u{e9}".into(), 0));
    }
}
