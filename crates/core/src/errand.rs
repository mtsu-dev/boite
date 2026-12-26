//! An errand: a program the core runs for itself, a sign-in or a question to an agent, and follows line by line.

use crate::{
    App,
    error::{Result, refuse},
};
use api::AccountId;
use host::{Child, ChildId, Host, Output, Spec};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    env,
    future::pending,
    sync::LazyLock,
    time::Duration,
};
use tokio::{runtime::Handle, select, sync::watch, time::sleep};

/// The longest line, in bytes. What comes after it is another one: a program that never ends its line fills no memory.
const LONGEST: usize = 16 << 20;

/// The longest that a limit on the time of an agent is, in milliseconds: the tests do not wait for a minute and a half.
static MOST: LazyLock<Option<Duration>> = LazyLock::new(|| {
    let set = env::var("BOITE_PATIENCE").ok().and_then(|most| most.parse().ok());
    set.map(Duration::from_millis)
});

/// How long an agent is waited for that has this limit.
pub fn patience(limit: Duration) -> Duration {
    MOST.map_or(limit, |most| limit.min(most))
}

/// Its process ends when this is dropped.
pub struct Errand {
    /// Taken only by `drop`.
    child: Option<Child>,
    said: VecDeque<Said>,
    /// What it wrote that is not a whole line yet, on its output and on its error stream.
    open: [Vec<u8>; 2],
    /// Turns true once the account it works with has to go.
    leaves: Option<watch::Receiver<bool>>,
    /// How long it may take to end by itself.
    patience: Option<Duration>,
    is_over: bool,
}

/// The accounts that errands work with. Each has whether it has to go.
#[derive(Default)]
pub struct Accounts(Mutex<HashMap<AccountId, watch::Sender<bool>>>);

/// An account that nothing works with any more, for as long as this lives.
pub struct Left<'a> {
    accounts: &'a Accounts,
    id: AccountId,
}

impl Accounts {
    fn work_with(&self, id: AccountId) -> Result<watch::Receiver<bool>> {
        let mut all = self.0.lock();
        all.retain(|_, account| *account.borrow() || account.receiver_count() > 0);
        let account = all.entry(id).or_insert_with(|| watch::Sender::new(false));
        if *account.borrow() {
            refuse!({ "says": "account-leaving", "accountId": id }, "this account is being removed");
        }
        Ok(account.subscribe())
    }

    /// Ends every errand of an account.
    pub async fn clear(&self, id: AccountId) -> Left<'_> {
        let account = self.0.lock().entry(id).or_insert_with(|| watch::Sender::new(false)).clone();
        account.send_replace(true);
        account.closed().await;
        Left { accounts: self, id }
    }
}

impl Drop for Left<'_> {
    fn drop(&mut self) {
        self.accounts.0.lock().remove(&self.id);
    }
}

/// The last thing is always how it ended.
#[derive(Debug)]
pub enum Said {
    Line(String),
    /// A line of its error stream.
    Complaint(String),
    Ended {
        code: Option<i32>,
    },
}

impl Errand {
    pub fn start(app: &App, spec: Spec) -> Result<Self> {
        let child = app.host.spawn(Host::new_child()?, spec);
        let (said, open) = (VecDeque::new(), [vec![], vec![]]);
        Ok(Self { child: Some(child), said, open, leaves: None, patience: None, is_over: false })
    }

    /// The same with the login of an account.
    pub fn with(app: &App, account: AccountId, spec: Spec) -> Result<Self> {
        let leaves = app.errands.work_with(account)?;
        let mut errand = Self::start(app, spec)?;
        errand.leaves = Some(leaves);
        Ok(errand)
    }

    /// From now on it works with the login of an account. It ends by itself when that one has to go.
    pub fn works_with(&mut self, app: &App, account: AccountId) -> Result<()> {
        self.leaves = Some(app.errands.work_with(account)?);
        Ok(())
    }

    /// Once nobody needs it, it hears that nothing more comes and ends by itself, within a time. An agent may be about to
    /// write down a login that was just renewed, of which the old one is worth nothing any more.
    pub fn may_finish(&mut self, patience: Option<Duration>) {
        self.patience = patience;
    }

    /// Ends it as its drop does, and waits until it is gone. Gives what nobody heard of it.
    pub async fn over(mut self) -> VecDeque<Said> {
        if !self.is_over
            && let Some(child) = self.child.take()
        {
            let rest = finish(child, self.leaves.take(), self.patience.unwrap_or_default()).await;
            self.read(0, &rest);
        }
        std::mem::take(&mut self.said)
    }

    pub fn id(&self) -> ChildId {
        self.child.as_ref().expect("held until dropped").id
    }

    pub fn write(&mut self, text: String) {
        if let Some(child) = &mut self.child
            && !text.is_empty()
        {
            child.write(text);
        }
    }

    /// Ends it now. What it said until then, and how it ended, are still to be heard.
    pub fn kill(&self) {
        if let Some(child) = &self.child {
            child.kill(Duration::ZERO);
        }
    }

    pub async fn next(&mut self) -> Said {
        while self.said.is_empty() {
            let child = self.child.as_mut().expect("held until dropped");
            let output = select! {
                output = child.next() => output,
                () = has_left(&mut self.leaves) => return Said::Ended { code: None },
            };
            match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    child.ack(at + bytes.len() as u64);
                    self.read(0, &bytes);
                }
                Output::Errors(bytes) => self.read(1, &bytes),
                Output::Exited(exit) => self.end(exit.code),
                Output::Lost(why) => {
                    self.read(1, why.as_bytes());
                    self.end(None);
                }
            }
        }
        self.said.pop_front().expect("not empty")
    }

    fn read(&mut self, stream: usize, bytes: &[u8]) {
        self.said.extend(lines(&mut self.open[stream], bytes).lines().map(|line| said(stream, line)));
    }

    /// What it was still writing is a line as well.
    fn end(&mut self, code: Option<i32>) {
        (self.patience, self.is_over) = (None, true);
        for stream in [0, 1] {
            let rest = std::mem::take(&mut self.open[stream]);
            self.said.extend(String::from_utf8_lossy(&rest).lines().map(|line| said(stream, line)));
        }
        self.said.push_back(Said::Ended { code });
    }
}

/// The whole lines among what was `open` and the `bytes` that follow. The rest stays open.
fn lines(open: &mut Vec<u8>, bytes: &[u8]) -> String {
    let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| open.len() + end + 1);
    open.extend_from_slice(bytes);
    let whole = if open.len() - whole > LONGEST { open.len() } else { whole };
    String::from_utf8_lossy(&open.drain(..whole).collect::<Vec<_>>()).into()
}

fn said(stream: usize, line: &str) -> Said {
    if stream == 0 { Said::Line(line.into()) } else { Said::Complaint(line.into()) }
}

impl Drop for Errand {
    fn drop(&mut self) {
        let Some(child) = self.child.take() else { return };
        match (self.patience, Handle::try_current()) {
            // What it left running may go on.
            _ if self.is_over => child.forget(),
            (Some(patience), Ok(here)) => drop(here.spawn(finish(child, self.leaves.take(), patience))),
            _ => end(child),
        }
    }
}

fn end(child: Child) {
    child.kill(Duration::ZERO);
    child.forget();
}

/// Lets a program end by itself, unless it takes too long or its account has to go.
async fn finish(mut child: Child, mut leaves: Option<watch::Receiver<bool>>, patience: Duration) -> Vec<u8> {
    child.close_input();
    let mut rest = vec![];
    let is_over = select! {
        () = over(&mut child, &mut rest) => true,
        () = has_left(&mut leaves) => false,
        () = sleep(patience) => false,
    };
    if !is_over {
        child.kill(Duration::ZERO);
        over(&mut child, &mut rest).await;
    }
    child.forget();
    rest
}

/// Puts what it still writes at the end of the `rest`.
async fn over(child: &mut Child, rest: &mut Vec<u8>) {
    loop {
        match child.next().await {
            Output::Wrote { at, bytes, .. } => {
                child.ack(at + bytes.len() as u64);
                rest.extend_from_slice(&bytes);
            }
            Output::Exited(_) | Output::Lost(_) => return,
            Output::Started { .. } | Output::Errors(_) => {}
        }
    }
}

/// The account that it works with has to go.
async fn has_left(leaves: &mut Option<watch::Receiver<bool>>) {
    match leaves {
        Some(leaves) => drop(leaves.wait_for(|leaves| *leaves).await),
        None => pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_never_ends_is_cut() {
        let mut open = vec![];
        assert_eq!(lines(&mut open, b"one\ntwo\nth"), "one\ntwo\n");
        assert_eq!(lines(&mut open, b"ree\n"), "three\n");
        assert_eq!(lines(&mut open, &vec![b'a'; LONGEST]), "");
        assert_eq!(lines(&mut open, b"a").len(), LONGEST + 1);
        assert!(open.is_empty());
    }
}
