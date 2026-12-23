//! How the process of an agent ends, and what that says of its turn.

use super::{
    agent::Agent,
    due::{BEGINS, PATIENCE},
};
use crate::{
    App, checkpoints,
    error::Result,
    processes,
    turns::{
        ends::{Again, End},
        review_loss,
        run::Run,
    },
};
use agents::Out;
use api::{TurnId, threads::BackgroundEnd};
use bytes::Buf;
use tokio::time::Instant;

impl Agent {
    /// Lets the agent end by itself, which is how it saves its conversation.
    pub fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.close_at = None;
            self.kill_at = Some(Instant::now() + PATIENCE);
            self.child.close_input();
        }
    }

    /// The process is over: so is its turn, if it did not say so itself.
    pub async fn leave(mut self) -> Result<()> {
        if !self.line.is_empty() {
            let line = self.line.copy_to_bytes(self.line.len());
            self.read(&line).await?;
        }
        if self.codec.is_fit().is_none() && self.run.turn.is_none() && !self.closed {
            // What waited for its word has its turn with it, which says how it went.
            self.give(true)?;
        }
        note_files(self.app, self.run.turn).await;
        if self.run.turn.is_some() {
            let mut out = Out::default();
            self.codec.dies(&mut out);
            self.commit(|_, _, _| Ok(out))?;
        }
        let exit = self.exit.unwrap_or_default();
        self.complaint += &self.mask.rest(&self.app.secrets.known);
        let complaint = self.complaint.trim();
        // Not one that failed: one that nobody can say anything of, because its host went away.
        let vanished = self.run.read > 0 && exit.code.is_none() && exit.signal.is_none();
        let again = if vanished { Again::AfterCrash } else { Again::AfterError };
        self.app.write(|tx| {
            self.run.lose_work(tx, BackgroundEnd::SessionEnded)?;
            if let Some(turn) = self.run.turn {
                let how = exit.code.map(|code| format!("code {code}"));
                let why = match how.or_else(|| exit.signal.map(|signal| format!("signal {signal}"))) {
                    Some(_) if self.is_late => format!("The agent did not start within {} s.", BEGINS.as_secs()),
                    Some(how) if complaint.is_empty() => {
                        format!("The agent ended before its answer did, with {how}.")
                    }
                    Some(how) => format!("The agent ended with {how}: {complaint}"),
                    None => format!("The agent could not run: {complaint}"),
                };
                self.run.end(tx, turn, End::Cut { why, again })?;
            }
            if let Ok(pid) = self.process {
                processes::end(tx, self.run.thread, pid, exit.code)?;
            }
            let is_idle = self.run.turn.is_none();
            Run::forget(tx, self.run.thread)?;
            if is_idle && !self.closed { review_loss(tx, self.run.thread) } else { Ok(()) }
        })?;
        self.child.forget();
        Ok(())
    }
}

/// A turn is about to end. What the person changes once they know is theirs.
pub async fn note_files(app: &'static App, turn: Option<TurnId>) {
    if let Some(turn) = turn {
        checkpoints::after(app, turn).await;
    }
}
