//! What the conversation of an agent hears of what it asked a contact.

use super::{answers::bare, find, requests::Kept};
use crate::{error::Result, letters, projects, store::Tx, talk, team::far::dashed, words};
use api::{
    contacts::{Decider, Outcome, Outside, Request},
    letters::{Correspondent, Letter, Origin},
    talk::{Contact, LONGEST},
    threads::{Thread, ThreadStatus},
};
use std::time::Duration;

/// How long the answer waits for the conversation that asked.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// How many conversations of an opened project the answer names.
const NAMED: usize = 20;

/// The conversation that asked hears what became of it, in a letter of its own core.
pub fn tell_asker(tx: &mut Tx, request: &Kept, threads: &[Contact]) -> Result<()> {
    let shown = &request.shown;
    let Some(asker) = shown.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten() else {
        return Ok(());
    };
    if asker.archived {
        return Ok(());
    }
    let name = find(tx, &shown.core_id)?.map_or_else(|| shown.contact.clone(), |known| known.name.clone());
    let title = words::start(&format!("Answer to your request to {name}"), 200);
    let end = shown.id.parse().map_err(anyhow::Error::msg::<String>)?;
    let from = Correspondent { machine: name.clone(), ..bare(shown.core_id.clone(), end, title) };
    let said = words::start(&body(shown, &name, threads)?, LONGEST);
    let project = projects::of(tx, &asker)?.map(|project| project.name);
    let letter = letters::new(tx, letters::name(), Origin::Contact, &asker, &asker, said);
    let contact = (!request.own_end).then(|| Outside { core_id: shown.core_id.clone(), name });
    talk::post(tx, Letter { from, contact, to_project: project, expires_at: tx.now + FRESH, ..letter })
}

fn body(shown: &Request, name: &str, threads: &[Contact]) -> Result<String> {
    let who = match shown.decided_by {
        Some(Decider::Owner) => name.to_string(),
        Some(Decider::Bot) => format!("{name}'s Operator"),
        Some(Decider::Match | Decider::Concierge) => format!("{name}'s Boite automatically"),
        None => format!("{name}'s Boite"),
    };
    if shown.status != Outcome::Accepted {
        return Ok(format!("{who} refused your request: {}", shown.reason.as_deref().unwrap_or("no reason given")));
    }
    if let Some(relation) = &shown.relation {
        let at = format!("{}/{}", dashed(name), relation.remote.thread_id);
        let title = serde_json::to_string(&relation.remote.title)?;
        return Ok(format!("{who} put you in touch with {title} ({at}). Write to it with boite send {at} <text>."));
    }
    let project = serde_json::to_string(shown.project.as_ref().map_or("", |project| &project.name))?;
    let mut named = vec![];
    for one in threads.iter().take(NAMED) {
        let status = if one.status == ThreadStatus::Idle { String::new() } else { format!(", {}", word(one.status)?) };
        let title = serde_json::to_string(&one.title)?;
        named.push(format!("{title} ({}/{}{status})", dashed(&one.machine), one.thread_id));
    }
    let list = if named.is_empty() {
        "No thread of it can be reached yet.".to_string()
    } else {
        format!("Its threads: {}.", named.join("; "))
    };
    Ok(format!(
        "{who} opened its project {project} to you. {list} Write to one with boite send <contact>/<thread-id> <text>; \
         boite threads shows them."
    ))
}

fn word(status: ThreadStatus) -> Result<String> {
    Ok(serde_json::to_value(status)?.as_str().unwrap_or_default().into())
}
