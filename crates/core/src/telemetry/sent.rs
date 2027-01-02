//! What leaves for the makers of Boite, and what they are asked to delete or to give back.

use super::{EVERY, Fact, Receipt, Telemetry};
use crate::{
    error::{Error, Result},
    policy, web,
};
use anyhow::{Context, anyhow, ensure};
use api::{
    Time,
    policy::Rule,
    telemetry::{Mode, State},
};
use bytes::Bytes;
use hyper::{
    Request,
    header::{CONTENT_TYPE, USER_AGENT},
};
use serde_json::{Map, Value, json};
use std::{mem, time::Duration};
use tokio::time::{sleep, timeout};

const LONGEST: Duration = Duration::from_secs(60 * 60);
const DAY: i64 = 86_400_000;

impl Telemetry {
    /// Sends what waits, for as long as the core runs.
    pub async fn follow(&self) {
        let mut failed = 0;
        loop {
            let due = self.kept.lock().due.from_now();
            tokio::select! {
                () = sleep(due) => {}
                () = self.stirred.notified() => continue,
            }
            // A day begins at midnight in UTC, for everybody.
            let tomorrow = Time((Time::now().0 / DAY + 1) * DAY);
            self.kept.lock().due = tomorrow;
            failed = if self.send().await.is_ok() { 0 } else { failed + 1 };
            let mut kept = self.kept.lock();
            if failed > 0 || !kept.waiting.is_empty() {
                kept.due = kept.due.min(Time::now() + LONGEST.min(EVERY * (1 << failed.min(4))));
            }
        }
    }

    /// `Err` when some of it has to be tried again.
    async fn send(&self) -> Result<()> {
        let _alone = self.sending.lock().await;
        // Whatever has to be deleted first, the choice goes on its own.
        let told = self.tell_choice().await;
        self.forget().await?;
        self.ping();
        let round = *self.round.borrow();
        let (body, events) = {
            let mut kept = self.kept.lock();
            let events = mem::take(&mut kept.waiting);
            let consent = &kept.consent;
            let body = match (kept.mode(), &consent.install_id) {
                (Mode::Enhanced, Some(id)) => json!({ "mode": "B", "install_id": id, "events": events }),
                _ => json!({ "mode": "A", "anonymous_id": consent.anonymous_id, "events": events }),
            };
            (body, events)
        };
        if !events.is_empty()
            && let Err(error) = self.post("track", &body).await
        {
            let mut kept = self.kept.lock();
            if *self.round.borrow() == round {
                let newer = mem::replace(&mut kept.waiting, events);
                kept.waiting.extend(newer);
                kept.trim();
            }
            return Err(error);
        }
        told
    }

    async fn tell_choice(&self) -> Result<()> {
        let choice = self.kept.lock().consent.choice.clone();
        let Some(Receipt { mode, uuid, .. }) = choice.filter(|choice| choice.pending) else { return Ok(()) };
        // An older Boite counted that somebody chose nothing.
        let is_off = mode == Mode::Off;
        if !is_off {
            self.post("consent", &json!({ "mode": mode, "receipt_id": uuid })).await?;
        }
        self.edit(|consent| {
            // Somebody may have chosen again meanwhile.
            if let Some(choice) = consent.choice.as_mut().filter(|choice| choice.uuid == uuid) {
                choice.pending = false;
                consent.choice.take_if(|_| is_off);
            }
        });
        Ok(())
    }

    async fn forget(&self) -> Result<()> {
        let all = self.kept.lock().consent.forget.clone();
        for id in all {
            self.post("forget", &json!({ "install_id": id })).await?;
            self.edit(|consent| consent.forget.retain(|left| *left != id));
        }
        Ok(())
    }

    async fn post(&self, what: &str, body: &Value) -> Result<Bytes> {
        let unavailable = |why: &str| Error::Unavailable(format!("telemetry: {why}"));
        let Some(relay) = &self.relay else { return Err(unavailable("no relay configured")) };
        // Not even a deletion leaves a machine whose administrator closed this.
        policy::check(Rule::Analytics)?;
        let request = Request::post(format!("{relay}/{what}"))
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, format!("Boite/{} (telemetry)", self.version))
            .body(serde_json::to_vec(body)?)?;
        let mut round = self.round.subscribe();
        let answer = tokio::select! {
            answer = web::send(request) => answer,
            _ = round.changed() => Err(anyhow!("somebody chose again")),
        };
        let answer = answer.and_then(|answer| {
            ensure!(answer.status().is_success(), "HTTP {}", answer.status());
            Ok(answer.into_body())
        });
        answer.map_err(|error| unavailable(&format!("{what}: {error:#}")))
    }

    pub async fn retry(&'static self) -> Result<State> {
        // What it says of the deletions is in the state.
        let _ = self.send().await;
        if !self.kept()?.consent.forget.is_empty() {
            let why = "telemetry: deletion is still pending; retry when the relay is available";
            return Err(Error::Unavailable(why.into()));
        }
        self.state()
    }

    pub async fn export(&'static self) -> Result<Map<String, Value>> {
        let id = {
            let kept = self.kept()?;
            kept.consent.install_id.clone().filter(|_| kept.mode() == Mode::Enhanced)
        };
        let Some(id) = id else {
            let data = json!({ "field": "mode", "expected": "enhanced" });
            return Err(Error::Wrong("telemetry export: expected enhanced mode".into(), data));
        };
        let _ = self.send().await;
        let answer = self.post("export", &json!({ "install_id": id })).await?;
        Ok(serde_json::from_slice(&answer).context("telemetry export: invalid relay response")?)
    }

    /// The core ends, and waits no longer for this than for anything else.
    pub async fn close(&self) {
        if self.count(&Fact::Ended(Time::now() - self.started)) {
            self.round.send_modify(|round| *round += 1);
            let _ = timeout(Duration::from_secs(1), self.send()).await;
        }
    }
}
