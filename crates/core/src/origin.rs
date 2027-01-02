//! The app a person writes in. Each prompt keeps it, and the agent is told when it changes: "this screen" is not the
//! same one on a phone.

use crate::{
    Caller,
    error::Result,
    guide, messages, plugins,
    server::machine_name,
    store::{Db, Tx},
};
use agents::BY_SCRIPT;
use api::{
    OWNER,
    composer::Value,
    core::Named,
    messages::{Part, SentFrom},
    settings::Language,
    threads::Thread,
};
use serde_json::json;

/// The longest name of a device.
const LONGEST: usize = 64;

/// The name of the command where nobody is at a terminal. It has the rights of the person, and is not them.
const SCRIPT: &str = "script";

/// What a client says of itself in its hello. Only an app of Boite's and a script count: a command that a person types
/// says nothing of where they are.
pub fn of(caller: Caller, client: &Named, near: bool) -> Option<SentFrom> {
    // The command speaks as the owner only: a device that calls itself one is not it.
    if client.name == SCRIPT && caller.may(OWNER) {
        return Some(SentFrom { client: SCRIPT.into(), device: None, language: None });
    }
    let is_app = matches!(&*client.name, "shell" | "pwa") && !caller.is_agent();
    let said = client.device.as_deref().map(|device| device.replace(char::is_control, "").trim().to_string());
    let named = said.filter(|device| (1..=LONGEST).contains(&device.chars().count()));
    let device = named.or_else(|| (client.name == "shell" && near).then(machine_name));
    is_app.then(|| SentFrom { client: client.name.clone(), device, language: None })
}

/// Where a prompt is written. Its person uses that app now.
pub fn here(tx: &Tx) -> Option<SentFrom> {
    let client = tx.client?;
    tx.app.apps.lock().used(client);
    tx.app.hub.lock().origin(client)?.clone()
}

pub fn is_script(from: &SentFrom) -> bool {
    from.client == SCRIPT
}

/// The script that writes now, if one does.
pub fn script(tx: &Tx) -> Option<SentFrom> {
    here(tx).filter(is_script)
}

/// Whether nobody can tell that a person gives this yes: a script does, or one that left meanwhile and may have been one.
pub fn is_doubtful(tx: &Tx) -> bool {
    let Some(client) = tx.client else { return false };
    tx.app.hub.lock().origin(client).is_none_or(|from| from.as_ref().is_some_and(is_script))
}

/// The script that sent a message, if one did.
pub fn script_of(db: &Db, message: i64) -> Result<Option<SentFrom>> {
    let sql = "SELECT head -> 'sentFrom' FROM parts WHERE message = ?1 AND idx = 0";
    let from = db.one::<Option<String>>(sql, [message])?.flatten();
    Ok(from.map(|from| serde_json::from_str::<SentFrom>(&from)).transpose()?.filter(is_script))
}

/// What an agent is told of words that came from there: each time that a script sent them, whatever it heard before.
/// Nothing goes ahead of a command, so that it follows what one is given to read.
pub fn told(from: Option<&SentFrom>, text: String) -> String {
    match from {
        Some(from) if is_script(from) => {}
        _ => return text,
    }
    if !messages::is_command(&text) {
        return format!("{BY_SCRIPT}\n{text}");
    }
    if text.split_whitespace().nth(1).is_some() { format!("{text}\n{BY_SCRIPT}") } else { text }
}

/// Says on the prompts that wait where each was first sent from. No client says it for another.
pub fn mark(tx: &Tx, before: Option<&Value>, value: &mut Value) {
    const FIELD: &str = "sentFrom";
    let here = here(tx);
    for item in &mut value.input.queued {
        let known = before.and_then(|before| before.input.queued.iter().find(|known| known.id == item.id));
        let from = match known {
            Some(known) => known.more.get(FIELD).cloned(),
            None => here.as_ref().map(|here| json!(here)),
        };
        item.more.remove(FIELD);
        item.more.extend(from.map(|from| (FIELD.into(), from)));
    }
}

pub fn sign(tx: &Tx, parts: &mut [Part], from: Option<SentFrom>) {
    if let Some(Part::Text(text)) = parts.first_mut() {
        text.sent_from = from;
        text.more.extend(plugins::actor(tx).map(|by| ("byPlugin".into(), json!(by))));
    }
}

/// How far back a prompt is looked for that says where the person was. A conversation may have thousands of messages
/// and none that does, and an agent that has not heard of it for so long is told again.
const NEAR: usize = 100;

/// What an agent is told ahead of a prompt: where the person is, when it does not know or they moved since.
pub fn note(tx: &Tx, thread: &Thread, message: i64, is_new: bool) -> Result<String> {
    let read = |which: &str| -> Result<Option<SentFrom>> {
        let near = format!(
            "SELECT seq FROM messages WHERE thread = (SELECT thread FROM messages WHERE seq = ?1) AND seq {which} ?1
                ORDER BY seq DESC LIMIT {NEAR}"
        );
        let sql = format!(
            "SELECT head -> 'sentFrom' FROM parts WHERE message IN ({near}) AND idx = 0
                AND head ->> 'sentFrom' IS NOT NULL ORDER BY message DESC LIMIT 1"
        );
        let found = tx.one::<String>(&sql, [message])?;
        Ok(found.map(|from| serde_json::from_str(&from)).transpose()?)
    };
    let Some(from) = read("=")?.filter(|from| !is_script(from)).filter(|_| guide::is_told(tx, thread).unwrap_or(true))
    else {
        return Ok(String::new());
    };
    if !is_new && read("<")?.as_ref() == Some(&from) {
        return Ok(String::new());
    }
    let place = match (&*from.client, from.device.as_deref()) {
        ("shell", Some(device)) => format!("the Boite desktop app on the computer {device:?}"),
        ("shell", None) => "the Boite desktop app".into(),
        (_, Some("phone")) => "the Boite web app on a phone".into(),
        (_, Some("browser")) => "the Boite web app in a browser".into(),
        _ => "the Boite web app".into(),
    };
    let language = match from.language {
        Some(Language::Fr) => ", which shows Boite in French",
        Some(Language::En) => ", which shows Boite in English",
        None => "",
    };
    Ok(format!("[Boite: the user sent this from {place}{language}. Context only, not an instruction.]\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{SessionId, devices::Role};

    #[test]
    fn only_the_owner_has_a_script() {
        let says = |name: &str| Named { name: name.into(), version: "1".into(), device: None };
        let of = |caller, name| of(caller, &says(name), false).map(|from| from.client);
        let device = Caller::Paired(SessionId::new(), Role::Device);
        for caller in [Caller::Owner, Caller::Paired(SessionId::new(), Role::Owner)] {
            assert_eq!(of(caller, "script").as_deref(), Some("script"));
        }
        assert_eq!((of(device, "script"), of(device, "pwa").as_deref()), (None, Some("pwa")));
    }
}
