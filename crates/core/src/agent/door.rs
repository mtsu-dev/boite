//! What lets the agent of a conversation in, and whatever it leaves running: one token, until the conversation is put
//! away. The journal has only the hash of it, so that a copy of the journal opens nothing.

use crate::{
    App,
    error::Result,
    store::{Db, Tx},
    team, token,
};
use api::{ThreadId, Time, close};

/// The token of a conversation. Once that was put away, it is another.
pub fn open(tx: &mut Tx, thread: ThreadId) -> Result<String> {
    let known = tx.one::<Time>("SELECT since FROM doors WHERE thread = ?1", [thread])?;
    let since = known.unwrap_or(tx.now);
    let token = token_of(tx.app, thread, since);
    if known.is_none() {
        let sql = "INSERT INTO doors (thread, key, since) VALUES (?1, ?2, ?3)";
        tx.execute(sql, (thread, token::hash(&token), since))?;
    }
    Ok(token)
}

/// Whoever has that token gets in no more, and leaves.
pub fn close(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if let Some(key) = tx.one::<String>("DELETE FROM doors WHERE thread = ?1 RETURNING key", [thread])? {
        tx.then(move |app| app.hub.lock().dismiss(&key, close::UNAUTHORIZED, "This conversation was put away."));
    }
    Ok(())
}

/// Closes what a core that was cut off had opened for conversations that never came to be.
pub fn sweep(tx: &mut Tx) -> Result<()> {
    tx.execute("DELETE FROM doors WHERE thread NOT IN (SELECT id FROM threads)", []).map(drop)
}

/// The conversation that a [key](crate::devices::Known::key) speaks for. A pass that only answers may speak for none.
pub fn holder(db: &Db, key: &str) -> Result<Option<ThreadId>> {
    let Some(thread) = db.one("SELECT thread FROM doors WHERE key = ?1", [key])? else { return Ok(None) };
    Ok((!team::is_sealed(db, thread)?).then_some(thread))
}

/// Any core of this folder finds it again without having kept it.
fn token_of(app: &App, thread: ThreadId, since: Time) -> String {
    token::hash(app.keys.sign(&format!("agent {thread} {}", since.0)))
}
