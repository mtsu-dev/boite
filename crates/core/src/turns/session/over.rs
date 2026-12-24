//! How the process of an agent ends, and what that says of its turn.

use super::{agent::Agent, due::PATIENCE};
use crate::{
    App, checkpoints,
    errand::patience,
    error::Result,
    logs::story,
    processes,
    providers::dsh,
    turns::{
        ends::{Again, End},
        resume, review_loss,
        run::Run,
    },
};
use agents::{Command, Event, Out};
use api::{
    TurnId,
    logs::Level,
    threads::{BackgroundEnd, Thread},
};
use bytes::Buf;
use host::Output;
use serde_json::Value;
use std::mem::take;
use tokio::time::Instant;

impl Agent {
    /// Lets the agent end by itself, which is how it saves its conversation.
    pub fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.close_at = None;
            self.kill_at = Some(Instant::now() + patience(PATIENCE));
            self.child.close_input();
        }
    }

    /// Its core ends, and it as well. Most agents say what a turn used only as that ends, so one at work is stopped for its
    /// count. Nothing else it says is taken: the next core finds the turn under way, and knows that it was cut.
    pub async fn last_count(mut self) -> Result<()> {
        if self.run.turn.is_none() || self.exit.is_some() || !self.codec.hears() {
            return Ok(());
        }
        let mut out = Out::default();
        self.codec.command(Command::Interrupt, &mut out);
        loop {
            if !out.stdin.is_empty() {
                self.child.write(take(&mut out.stdin));
            }
            for event in take(&mut out.events) {
                if let Event::Usage(usage) = event {
                    let sql = "UPDATE runs SET data = json_set(data, '$.usage', json(?2)) WHERE id = ?1";
                    let counted = (self.run.thread, serde_json::to_string(&usage)?);
                    self.app.write(|tx| tx.execute(sql, counted))?;
                } else if matches!(event, Event::Done(_)) {
                    return Ok(());
                }
            }
            match self.child.next().await {
                Output::Wrote { bytes, .. } => self.line.extend_from_slice(&bytes),
                Output::Exited(_) | Output::Lost(_) => return Ok(()),
                Output::Started { .. } | Output::Errors(_) => {}
            }
            while let Some(end) = self.line.iter().position(|byte| *byte == b'\n') {
                let line = self.line.split_to(end + 1);
                self.codec.line(&String::from_utf8_lossy(&line[..end]), &mut out);
            }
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
        self.run.complaint += &self.mask.rest(&self.app.secrets.known);
        let said = self.run.complaint.trim().to_string();
        let complaint = dsh::explain(&said);
        // Not one that failed: one that nobody can say anything of, because its host went away.
        let vanished = self.run.read > 0 && exit.code.is_none() && exit.signal.is_none();
        let again = if vanished { Again::AfterCrash } else { Again::AfterError };
        // How each of those it started ended, where the system tells: it forgets them with the agent.
        let is_told = host::FOLLOWS.0 == "events" && !vanished;
        let last = if is_told { self.app.host.measure(vec![self.run.child]).await } else { vec![] };
        // What a person stops is no loss, nor is what Boite closes.
        let lost = if self.closed || self.run.interrupted { vec![] } else { self.codec.lost() };
        self.app.write(|tx| {
            self.run.lose_work(tx, lost, BackgroundEnd::SessionEnded)?;
            let how = match (exit.code, exit.signal) {
                (Some(code), _) => format!("exited with code {code}"),
                (None, Some(signal)) => format!("was ended by signal {signal}"),
                (None, None) => "could not run".into(),
            };
            let agent = tx.get::<Thread>(self.run.thread)?.provider_id;
            if exit.code.is_none() && exit.signal.is_none() && !vanished {
                let event = (&*agent, "driver.process.spawn-failed");
                let message = format!("the {agent} agent could not be started");
                story::about(self.run.thread, Level::Warn, event, message, Value::Null);
            }
            if let Some(turn) = self.run.turn {
                let said = if complaint.is_empty() { String::new() } else { format!(": {complaint}") };
                let why = format!("the {agent} agent {how}{said}");
                let is_unborn = (self.run.read == 0 || self.codec.unanswered().is_some()) && !self.run.interrupted;
                if !is_unborn
                    || !self.run.protocol.starts_again(exit.code, complaint)
                    || !resume::start_again(tx, turn)?
                {
                    self.run.end(tx, turn, End::Cut { why, again })?;
                }
            } else if !self.closed && !vanished && exit.code != Some(0) {
                story::crashed(self.run.thread, &agent, &how, &said);
            }
            if let Ok(pid) = self.process {
                processes::end(tx, self.run.thread, pid, exit.code)?;
            }
            if let Some(last) = last.iter().find(|measure| measure.child == self.run.child) {
                processes::note(tx, self.run.thread, &last.inside)?;
            }
            let is_idle = self.run.turn.is_none();
            Run::forget(tx, self.run.thread)?;
            if is_idle && !self.closed { review_loss(tx, self.run.thread) } else { Ok(()) }
        })?;
        self.child.forget();
        dsh::clear(self.app, &self.run);
        Ok(())
    }
}

/// A turn is about to end. What the person changes once they know is theirs.
pub async fn note_files(app: &'static App, turn: Option<TurnId>) {
    if let Some(turn) = turn {
        checkpoints::after(app, turn).await;
    }
}
