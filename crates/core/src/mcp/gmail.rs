//! The server of Gmail, which the [mail](crate::mochis::mail) of a mochi is read through. It is one like any other, but
//! that Boite asks it something by itself, and only ever to read.

use super::{
    Kept, all,
    link::{Answer, Ear, Link, Target, Trouble, VERSIONS},
    oauth::Source,
    save,
    session::{deaf, greeting},
};
use crate::{
    App,
    error::Result,
    policy,
    store::{Db, Document as _, Tx},
};
use api::{
    mcp::{OAuth, Patch, SaveParams, Scope, Server, Transport, Values, Way},
    policy::Rule,
};
use parking_lot::Mutex;
use serde_json::{Value, from_str, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::timeout;

pub const ADDRESS: &str = "https://gmailmcp.googleapis.com/mcp/v1";
/// Mail can be read through Boite, whatever a server or a person asks for.
pub const SCOPE: &str = "https://www.googleapis.com/auth/gmail.readonly";
const PATIENCE: Duration = Duration::from_secs(30);

/// The sessions Boite itself has open, by server, each with the edition it is of.
#[derive(Default)]
pub struct Mails(Mutex<HashMap<String, (u64, Arc<Link>)>>);

impl Mails {
    /// The server is not what it was, or its person is not signed in there any more.
    pub fn leave(&self, server: &str) {
        self.0.lock().remove(server);
    }
}

pub fn is_one(server: &Server) -> bool {
    matches!(&server.way, Way::Http { url, oauth: Some(_) } if url == ADDRESS)
}

pub fn find(db: &Db, id: Option<&String>) -> Result<Option<Server>> {
    Ok(id.map(|id| db.find::<Server>(id.clone())).transpose()?.flatten().filter(is_one))
}

/// The one a mailbox is read through: its own, else one where somebody is signed in, else the first.
pub fn choose(app: &App, db: &Db, own: Option<&String>) -> Result<Option<Server>> {
    if let Some(own) = find(db, own)? {
        return Ok(Some(own));
    }
    let mut all: Vec<_> = all(db)?.into_iter().filter(is_one).collect();
    let at = all.iter().position(|server| entry(app, server) == Entry::Open).unwrap_or(0);
    Ok((at < all.len()).then(|| all.swap_remove(at)))
}

/// Puts one in, which no conversation has: mail is read whatever its switches say.
pub fn install(tx: &mut Tx) -> Result<Server> {
    policy::check(Rule::Mcp)?;
    let taken: Vec<_> = all(tx)?.into_iter().map(|server| server.name.to_lowercase()).collect();
    let names = (1..).map(|number| if number == 1 { "Gmail".into() } else { format!("Gmail {number}") });
    let name = names.into_iter().find(|name: &String| !taken.contains(&name.to_lowercase())).unwrap_or_default();
    let oauth = Some(OAuth { client_id: None, scope: Some(SCOPE.into()) });
    save(
        tx,
        SaveParams {
            id: None,
            name,
            transport: Transport::Http,
            command: None,
            args: None,
            url: Some(ADDRESS.into()),
            oauth,
            enabled: Some(false),
            scope: Scope::Global,
            project_ids: vec![],
            env: Values::default(),
            headers: Values::default(),
            secret_env: Patch::default(),
            secret_headers: Patch::default(),
        },
    )
}

/// What an agent is told of what such a server refuses, so that it neither tries again nor asks for more.
pub fn only_reads(server: &Server) -> Option<String> {
    let is_it = matches!(&server.way, Way::Http { url, .. } if url == ADDRESS);
    is_it.then(|| {
        format!(
            "{} is read-only in Boite (gmail.readonly): sending, replying, forwarding, drafts, deleting, spam and labels \
             are refused. Do not retry and do not ask for more access; tell the user what you would have done instead.",
            server.name
        )
    })
}

/// Whether a server lets Boite in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Open,
    /// It did, and does not any more.
    Lost,
    Closed,
}

pub fn entry(app: &App, server: &Server) -> Entry {
    match app.mcp.safe.of(&server.id).grant {
        Some(grant) if grant.lost => Entry::Lost,
        Some(grant) if grant.is_good(server) => Entry::Open,
        _ => Entry::Closed,
    }
}

/// Whether it has a client that its person made.
pub fn has_client(app: &App, server: &Server) -> bool {
    let grant = app.mcp.safe.of(&server.id).grant;
    grant.is_some_and(|grant| grant.clients.values().any(|client| client.source == Source::User))
}

/// Why a tool gives nothing. What the server said about it stays here: it may quote a mail.
#[derive(Debug, PartialEq)]
pub enum Miss {
    /// It refuses what it was asked for, and always will.
    Refused(String),
    /// Too much was asked, or nobody answers. Another time it may.
    Later(String),
}

/// Asks a tool. What it answers is its structured content, or the JSON in its first text.
pub async fn ask(app: &'static App, server: &Server, tool: &str, arguments: Value) -> std::result::Result<Value, Miss> {
    let asked = call(app, server, json!({ "name": tool, "arguments": arguments }));
    let late = |_| Err(Trouble::silent("Gmail did not answer in time"));
    let answer = timeout(PATIENCE, asked).await.unwrap_or_else(late);
    if let Err(Trouble::Failed { .. } | Trouble::Gone { .. }) = answer {
        // The next question begins another session.
        app.mcp.mails.leave(&server.id);
    }
    match answer {
        Ok(answer) if answer["isError"] == true => {
            let said: Vec<_> = answer["content"].as_array().into_iter().flatten().map(text).collect();
            Err(refusal(tool, &said.join(" ")))
        }
        Ok(answer) => Ok(content(&answer)),
        Err(Trouble::Said(fault)) => Err(refusal(tool, &fault.message)),
        Err(Trouble::Failed { status: Some(status), .. }) => {
            let hint = if status == 403 { ": its API may be off in the project of the client" } else { "" };
            Err(Miss::Later(format!("Gmail answered {status}{hint}")))
        }
        Err(trouble) => Err(Miss::Later(format!("Gmail could not be asked: {}", trouble.text()))),
    }
}

/// Asks in the session that is open, or in a new one.
async fn call(app: &'static App, server: &Server, asked: Value) -> Answer {
    let edition = app.read(|view| Ok(Kept::of(view, server.id.clone())?.edition))?;
    let known = app.mcp.mails.0.lock().get(&server.id).filter(|(of, _)| *of == edition).cloned();
    let link = match known {
        Some((_, link)) => link,
        None => {
            let ear: Ear = Arc::new(|message| deaf(&message));
            let own = app.mcp.safe.of(&server.id);
            let to = Target { server, own, folder: "", grace: Duration::ZERO, env: None, agent: None };
            let link = Arc::new(Link::open(app, to, greeting(VERSIONS[0]), ear).await?);
            app.mcp.mails.0.lock().insert(server.id.clone(), (edition, link.clone()));
            link
        }
    };
    link.ask("tools/call", asked).await
}

fn text(part: &Value) -> &str {
    part["text"].as_str().unwrap_or_default()
}

fn content(answer: &Value) -> Value {
    let given = &answer["structuredContent"];
    if given.as_object().is_some_and(|given| !given.is_empty()) {
        return given.clone();
    }
    let first = answer["content"].as_array().and_then(|parts| parts.iter().find(|part| part["type"] == "text"));
    first.and_then(|part| from_str(text(part)).ok()).unwrap_or_default()
}

/// What the words of a refusal mean.
fn refusal(tool: &str, said: &str) -> Miss {
    const BUSY: [&str; 5] = ["resource_exhausted", "unavailable", "deadline_exceeded", "rate limit", "quota"];
    const CODES: [&str; 5] = ["429", "500", "502", "503", "504"];
    let said = said.chars().take(2_000).collect::<String>().to_lowercase();
    let has_code = said.split(|letter: char| !letter.is_ascii_alphanumeric()).any(|word| CODES.contains(&word));
    if has_code || BUSY.iter().any(|busy| said.contains(busy)) {
        Miss::Later(format!("{tool} is busy"))
    } else {
        Miss::Refused(format!("{tool} refused"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_that_passes_is_told_from_one_that_stays() {
        for busy in ["HTTP 429", "RESOURCE_EXHAUSTED: slow down", "Quota exceeded", "error 503."] {
            assert_eq!(refusal("one", busy), Miss::Later("one is busy".into()), "{busy}");
        }
        for final_one in ["NOT_FOUND", "no mail 14290", "Invalid id value"] {
            assert_eq!(refusal("one", final_one), Miss::Refused("one refused".into()), "{final_one}");
        }
    }

    #[test]
    fn an_answer_is_read_from_either_place() {
        let given = json!({ "threads": [] });
        assert_eq!(content(&json!({ "structuredContent": given, "content": [] })), given);
        assert_eq!(content(&json!({ "content": [{ "type": "text", "text": given.to_string() }] })), given);
        assert_eq!(content(&json!({ "content": [{ "type": "text", "text": "none" }] })), Value::Null);
    }
}
