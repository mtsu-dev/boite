//! What Codex says of the plan of its account, when it is asked outside a conversation.

use crate::{
    App, ask,
    errand::{Errand, Said},
    error::{Result, refuse},
};
use agents::{Out, Session, codex, rpc};
use api::{
    accounts::{Account, Limits},
    code,
};
use serde_json::{Value, json};
use std::mem::take;

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let mut codex = Talk::open(app, account).await?;
    Ok(codex::limits(&codex.ask("account/rateLimits/read", json!({})).await?))
}

/// A Codex that works on nothing: it answers for its account. It ends when this is dropped.
pub struct Talk {
    errand: Errand,
    rpc: rpc::Rpc<()>,
}

impl Talk {
    pub async fn open(app: &'static App, account: &Account) -> Result<Self> {
        let (_, _, errand) = ask::start(app, account, Session::default())?;
        let mut talk = Self { errand, rpc: rpc::Rpc::default() };
        let info = json!({ "name": "boite", "title": "Boite", "version": *crate::update::VERSION });
        talk.ask("initialize", json!({ "clientInfo": info, "capabilities": { "experimentalApi": true } })).await?;
        let mut out = Out::default();
        rpc::notify(&mut out, "initialized", json!({}));
        talk.errand.write(out.stdin);
        Ok(talk)
    }

    pub async fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        let mut out = Out::default();
        self.rpc.ask(&mut out, method, params, ());
        loop {
            self.errand.write(take(&mut out.stdin));
            match self.errand.next().await {
                Said::Line(line) => match self.rpc.read(&line) {
                    Some(rpc::Message::Answer { result: Ok(answer), .. }) => return Ok(answer),
                    // Its own words can hold what the server of the account answered.
                    Some(rpc::Message::Answer { .. }) => {
                        refuse!("Codex could not read the limits of this account. Look at its sign-in in Providers.")
                    }
                    Some(rpc::Message::Request { id, method, .. }) => {
                        rpc::refuse(
                            &mut out,
                            &id,
                            code::UNKNOWN_METHOD,
                            &format!("no {method} outside a conversation"),
                        );
                    }
                    Some(rpc::Message::Notice { .. }) | None => {}
                },
                Said::Complaint(_) => {}
                Said::Ended { .. } => refuse!("Codex ended before it answered."),
            }
        }
    }
}
