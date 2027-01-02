//! How the process of an agent ends, and what that says of its turn.

use super::{agent::Agent, due::PATIENCE, look::bill};
use crate::{
    artifacts::answers,
    errand::patience,
    error::Result,
    logs::story,
    processes,
    providers::dsh,
    turns::{
        ends::{Again, End},
        resume, review_loss,
        run::{Leaves, Run},
    },
};
use agents::{Command, Event, Out};
use api::{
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
            if self.run.leaves == Leaves::No {
                self.run.leaves = Leaves::Closed;
            }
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
        self.run.complaint += &self.mask.rest(&self.app.secrets.known);
        let said = self.run.complaint.trim().to_string();
        let was_idle = self.run.turn.is_none();
        if !was_idle {
            let mut out = Out::default();
            self.codec.dies(&said, &mut out);
            if !self.closed {
                // Its last line has no end, and names what it shows all the same.
                self.run.pictures = answers::pictures(self.app, &self.run, &out.events, true).await;
            }
            self.commit(|_, _, _| Ok(out))?;
        } else if let Some(tally) = self.codec.bills().and_then(|its| bill(&self.run.session, its)) {
            self.commit(|_, codec, _| {
                let mut out = Out::default();
                codec.billed(&tally, &mut out);
                Ok(out)
            })?;
        }
        let exit = self.exit.unwrap_or_default();
        let complaint = dsh::explain(&said);
        // Not one that failed: one that nobody can say anything of, because its host went away.
        let vanished = self.run.read > 0 && exit.code.is_none() && exit.signal.is_none();
        // Nor one that the core itself ends: its turn goes on in the next one.
        let again = if vanished || self.closed { Again::AfterCrash } else { Again::AfterError };
        // How each of those it started ended, where the system tells: it forgets them with the agent.
        let is_told = host::FOLLOWS.0 == "events" && !vanished;
        let last = if is_told { self.app.host.measure(vec![self.run.child]).await } else { vec![] };
        // What a person stops is no loss, nor is what Boite closes.
        let lost = if self.closed || self.run.interrupted { vec![] } else { self.codec.lost() };
        self.run.change(self.app, |run, tx| {
            run.lose_work(tx, lost, BackgroundEnd::SessionEnded)?;
            let how = match (exit.code, exit.signal) {
                (Some(code), _) => format!("exited with code {code}"),
                (None, Some(signal)) => format!("was ended by signal {signal}"),
                (None, None) => "could not run".into(),
            };
            let agent = tx.get::<Thread>(run.thread)?.provider_id;
            let could_not_run = exit.code.is_none() && exit.signal.is_none() && !vanished;
            if could_not_run {
                let event = (&*agent, "driver.process.spawn-failed");
                let message = format!("the {agent} agent could not be started");
                story::about(run.thread, Level::Warn, event, message, Value::Null);
            }
            if let Some(turn) = run.turn {
                let said = if complaint.is_empty() { String::new() } else { format!(": {complaint}") };
                let why = format!("the {agent} agent {how}{said}");
                let is_unborn = (run.read == 0 || self.codec.unanswered().is_some()) && !run.interrupted;
                let is_full = resume::is_full(complaint, could_not_run);
                let may_start = is_unborn && (is_full || run.protocol.starts_again(exit.code, complaint));
                if !may_start || !resume::start_again(tx, turn, &why, is_full)? {
                    run.end(tx, turn, End::Cut { why, again })?;
                }
            } else if was_idle && !self.closed && !vanished && exit.code != Some(0) {
                story::crashed(run.thread, &agent, &how, &said);
            }
            if let Ok(pid) = self.process {
                processes::end(tx, run.thread, pid, exit.code)?;
            }
            if let Some(last) = last.iter().find(|measure| measure.child == run.child) {
                processes::note(tx, run.thread, &last.inside)?;
            }
            let is_idle = run.turn.is_none();
            Run::forget(tx, run.thread)?;
            run.hands_on(tx)?;
            if is_idle && !self.closed { review_loss(tx, run.thread) } else { Ok(()) }
        })?;
        self.child.forget();
        dsh::clear(&self.run);
        Ok(())
    }
}
