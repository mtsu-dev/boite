//! The sessions that a conversation left when it changed accounts. Back on one of those, the agent goes on with what it
//! knows, and is told only what was said since, as long as that is not too much.

use crate::{
    error::Result,
    messages,
    store::{Db, Document, Tx},
    turns,
};
use api::{
    AccountId, ThreadId, TurnId,
    threads::{Context, Thread},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    /// The last session on each account but the present one.
    saved: HashMap<AccountId, Saved>,
    /// The present session, when it is one of those.
    back: Option<Back>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    provider_id: String,
    session_id: String,
    resume_at: Option<String>,
    /// The last turn it has.
    after: TurnId,
    cwd: String,
    context: Option<Context>,
    model: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Back {
    generation: u64,
    after: TurnId,
}

impl Document for Left {
    const NAME: &'static str = "left";
    type Id = ThreadId;
}

impl Saved {
    /// Whether `thread` can go on from it with another account.
    fn is_good(&self, db: &Db, thread: &Thread, provider: &str) -> Result<bool> {
        Ok(self.provider_id == provider
            && self.cwd == thread.cwd
            && messages::missed(db, thread.id, self.after, i64::MAX)?.is_some())
    }
}

/// Whether the agent of this account would remember the conversation.
pub fn comes_back(db: &Db, thread: &Thread, (account, provider): (AccountId, &str)) -> Result<bool> {
    Left::of(db, thread.id)?.saved.get(&account).map_or(Ok(false), |saved| saved.is_good(db, thread, provider))
}

/// Has `thread` leave the session it has for the one of its next account, or for none. It is not written yet, and
/// still on the account it leaves.
pub fn switch(tx: &mut Tx, thread: &mut Thread, (account, provider): (AccountId, &str)) -> Result<()> {
    let mut left = Left::of(tx, thread.id)?;
    left.saved.remove(&thread.account_id);
    if let Some(session_id) = thread.session_id.clone()
        && let Some(after) = last_known(tx, thread, left.back.as_ref())?
    {
        let saved = Saved {
            provider_id: thread.provider_id.clone(),
            session_id,
            resume_at: thread.session_resume_at.clone(),
            after,
            cwd: thread.cwd.clone(),
            context: thread.context.clone(),
            model: thread.model.clone(),
        };
        left.saved.insert(thread.account_id, saved);
    }
    turns::forget_session(thread);
    left.back = None;
    if let Some(saved) = left.saved.remove(&account)
        && saved.is_good(tx, thread, provider)?
    {
        left.back = Some(Back { generation: thread.session_generation, after: saved.after });
        thread.session_id = Some(saved.session_id);
        thread.session_resume_at = saved.resume_at;
        thread.context = saved.context;
    }
    left.put(tx, thread.id)
}

/// The last turn that the present session has whole. One that failed or was stopped is maybe not in it.
fn last_known(db: &Db, thread: &Thread, back: Option<&Back>) -> Result<Option<TurnId>> {
    let sql = "SELECT id FROM turns WHERE thread = ?1 AND data ->> 'status' = 'done'
               AND data ->> '$.execution.sessionGeneration' = ?2 ORDER BY rowid DESC LIMIT 1";
    let own = db.one(sql, (thread.id, thread.session_generation as i64))?;
    Ok(own.or(back.filter(|back| back.generation == thread.session_generation).map(|back| back.after)))
}

/// The last turn that the present session has, when others came between that one and the next prompt.
pub fn missed_since(db: &Db, thread: &Thread) -> Result<Option<TurnId>> {
    let Some(back) = Left::of(db, thread.id)?.back else { return Ok(None) };
    let known = last_known(db, thread, Some(&back))?;
    Ok(known.filter(|known| back.generation == thread.session_generation && *known == back.after))
}
