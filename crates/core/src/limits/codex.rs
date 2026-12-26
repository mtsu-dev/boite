//! What Codex says of the plan of its account, when it is asked outside a conversation.

use crate::{
    App, ask,
    errand::{Errand, Said},
    error::{Error, Result, refuse},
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
    match codex.ask("account/rateLimits/read", json!({})).await? {
        Ok(said) => Ok(codex::limits(&said)),
        Err(fault) => Err(refusal(&fault)),
    }
}

/// Only a sign-in that is missing or rejected is the fault of the account: nobody repairs one that works because
/// OpenAI could not be reached.
fn refusal(fault: &str) -> Error {
    let said = fault.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| said.contains(word));
    let token = says(&["token"]) && says(&["expired", "invalid", "revoked"]);
    if token || says(&["authentication required", "not logged in", "unauthorized", "401"]) {
        return Error::Because(
            "Codex is not signed in to a subscription. Look at its sign-in in Providers.".into(),
            json!({ "says": "limits-signed-out", "name": "Codex" }),
        );
    }
    if says(&["error sending request", "timed out", "timeout", "time out", "connect", "dns", "network"]) {
        return Error::Because(
            "Codex could not reach OpenAI to read the limits of this account. Boite asks again in five minutes.".into(),
            json!({ "says": "limits-offline", "name": "Codex" }),
        );
    }
    let why: String = fault.chars().take(200).collect();
    let data = json!({ "says": "limits-refused", "name": "Codex", "why": why });
    Error::Because(format!("Codex could not read the limits of this account: {why}"), data)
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
        let hello = json!({ "clientInfo": info, "capabilities": { "experimentalApi": true } });
        if let Err(fault) = talk.ask("initialize", hello).await? {
            refuse!("{fault}");
        }
        let mut out = Out::default();
        rpc::notify(&mut out, "initialized", json!({}));
        talk.errand.write(out.stdin);
        Ok(talk)
    }

    /// Its answer, or the words it refuses with.
    pub async fn ask(&mut self, method: &str, params: Value) -> Result<Result<Value, String>> {
        let mut out = Out::default();
        self.rpc.ask(&mut out, method, params, ());
        loop {
            self.errand.write(take(&mut out.stdin));
            match self.errand.next().await {
                Said::Line(line) => match self.rpc.read(&line) {
                    Some(rpc::Message::Answer { result, .. }) => return Ok(result.map_err(|fault| fault.message)),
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
                Said::Ended { .. } => {
                    refuse!({ "says": "limits-ended", "name": "Codex", "why": "" }, "Codex ended before it answered.")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn the_sign_in_is_blamed_only_when_codex_blames_it() {
        let refusal = |fault| refusal(fault).problem().message;
        let said = refusal("codex account authentication required to read rate limits");
        assert!(said.ends_with("Look at its sign-in in Providers."), "{said}");
        let said = refusal("failed to fetch codex rate limits: error sending request for url (https://example.com)");
        assert!(said.starts_with("Codex could not reach OpenAI") && !said.contains("sign-in"), "{said}");
        assert_eq!(
            refusal("unexpected payload"),
            "Codex could not read the limits of this account: unexpected payload"
        );
    }
}
