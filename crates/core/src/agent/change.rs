//! The change of what a conversation runs on, from the moment an agent asked for it.
//!
//! It waits for the turns of both ends to be over, and for the owner to approve it on a card in the conversation that
//! asked. It is the document `model/<target>`: a selection that somebody else makes meanwhile, or a turn that starts,
//! puts an end to it.

use super::{
    card,
    model::{is_connected, picked, said},
};
use crate::{
    App, asks, drafts,
    error::{Error, Result, log, refuse},
    mochis, protected,
    store::{Db, Document, Tx},
    talk,
    team::{self, far},
    threads, turns,
};
use api::{
    AccountId, QuestionId, ThreadId, TurnId,
    accounts::Account,
    agent::{Applies, ModelSet, Pick},
    questions::{Question, QuestionAnswer},
    threads::{Thread, UpdateParams},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const BEYOND: &str = "target: expected a reachable local thread";

#[derive(Clone, Serialize, Deserialize)]
pub struct Change {
    source: ThreadId,
    /// The choices of both ends when it was asked for.
    versions: (u64, u64),
    pub pick: Pick,
    /// Where that runs.
    account: AccountId,
    /// Does not wait for the turn of the target to end by itself.
    pub now: bool,
    /// The turn it stopped, which goes on afterwards.
    pub stopped: Option<TurnId>,
    /// Why the last turn of a subagent that is to go on was cut, once it only waits for this.
    #[serde(default)]
    resumes: Option<String>,
    card: Option<QuestionId>,
    /// That card says that the whole conversation is read again.
    #[serde(default)]
    pub warned: bool,
    approved: bool,
    /// Its owner allows the next ones too, once this one is made.
    #[serde(default)]
    trusted: bool,
}

impl Change {
    /// Whether a conversation runs on that already.
    fn is_made(&self, to: &Thread) -> bool {
        let now = picked(to);
        (self.account, &self.pick.model, &self.pick.effort) == (to.account_id, &now.model, &now.effort)
    }
}

/// Who may change a conversation without asking again: the document `trusts/<target>`. The next choice that a person
/// makes ends it, and so does the end of this core.
#[derive(Default, Serialize, Deserialize)]
struct Trust {
    version: u64,
    sources: HashMap<ThreadId, u64>,
}

impl Document for Option<Change> {
    const NAME: &str = "model";
    type Id = ThreadId;
}

impl Document for Trust {
    const NAME: &str = "trusts";
    type Id = ThreadId;
}

fn pending(db: &Db, target: ThreadId) -> Result<Option<Change>> {
    Document::of(db, target)
}

fn forget(tx: &mut Tx, target: ThreadId) -> Result<()> {
    Option::<Change>::forget(tx, target)
}

/// The conversations that a change of this one, or by this one, waits for.
fn concerned(db: &Db, thread: ThreadId) -> Result<Vec<ThreadId>> {
    let sql =
        "SELECT substr(id, 7) FROM documents WHERE id GLOB 'model/*' AND ?1 IN (substr(id, 7), data ->> 'source')";
    db.all(sql, [thread], |row| row.get(0))
}

fn running(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    Ok(turns::active(db, thread)?.into_iter().next())
}

/// Whether a conversation does not find another one. Somebody may have put an end to it. A mochi says nothing of what
/// those that it looks after run on.
pub fn is_beyond(db: &Db, from: ThreadId, to: &Thread) -> Result<bool> {
    let is_near = from == to.id || to.parent_thread_id == Some(from);
    Ok(!is_near && !talk::is_found(db, from, to)?)
}

/// Refuses for a conversation whose model an agent cannot change, or not during this turn.
fn check(db: &Db, thread: &Thread) -> Result<()> {
    let id = thread.id;
    // Whoever has one work, on another machine or for one answer, chose what it runs on.
    let is_theirs = far::guest(db, id)?.is_some() || team::is_unattended(db, id)? || protected::is_bound(db, id)?;
    if thread.archived || is_theirs {
        refuse!("threadId: expected an open local conversation or delegate");
    }
    let Some(turn) = running(db, id)? else { return Ok(()) };
    let busy = match turn.execution.operation {
        Some(Operation::Keepalive) => Some("a cache keepalive ping is running"),
        _ if turn.status == TurnStatus::Queued => Some("a turn is queued"),
        Some(Operation::Compact) => Some("a compaction is running"),
        _ => None,
    };
    if let Some(busy) = busy {
        refuse!("threadId: wait for a regular turn ({id}: {busy}); ask again once it ends");
    }
    if turn.execution.selection_version != thread.selection_version {
        refuse!("threadId: wait for a successful turn on the current selection");
    }
    Ok(())
}

pub fn change(
    tx: &mut Tx,
    source: ThreadId,
    target: ThreadId,
    account: &Account,
    pick: Pick,
    now: bool,
) -> Result<ModelSet> {
    let (from, to) = (tx.get::<Thread>(source)?, tx.get::<Thread>(target)?);
    if is_beyond(tx, source, &to)? {
        refuse!("{BEYOND}");
    }
    if now && to.parent_thread_id != Some(source) {
        refuse!(
            "now: expected a direct delegate of this thread as the target; for this thread or another, the change \
             waits for the turns to end"
        );
    }
    if running(tx, source)?.is_none_or(|turn| turn.status != TurnStatus::Running) {
        refuse!("threadId: request a model during a running turn");
    }
    if turns::is_stopping(tx, source)? {
        refuse!("threadId: this turn is stopping; ask again in the next one");
    }
    check(tx, &from)?;
    check(tx, &to)?;
    if drafts::waits(tx, target)? {
        refuse!("threadId: the user has input waiting");
    }
    if !mochis::may_run(tx, target, account, pick.model.clone())? {
        refuse!("model: a mochi runs only on the models its settings allow");
    }
    let held = pending(tx, target)?;
    if held.as_ref().is_some_and(|held| held.source != source || held.card.is_some()) {
        refuse!("target: another model request is pending");
    }
    forget(tx, target)?;
    // What an earlier wish stopped or held back goes on once this one is settled.
    let (stopped, resumes) = held.map_or((None, None), |held| (held.stopped, held.resumes));
    let owes = stopped.is_some() || resumes.is_some();
    let mut new = Change {
        source,
        versions: (from.selection_version, to.selection_version),
        pick: pick.clone(),
        account: account.id,
        now: now || owes,
        stopped,
        resumes,
        card: None,
        warned: false,
        approved: false,
        trusted: false,
    };
    let before = picked(&to);
    if new.is_made(&to) {
        if owes {
            new.approved = true;
            Some(new).put(tx, target)?;
            advance(tx, target)?;
        }
        return Ok(said(&to, account, before, Applies::Unchanged));
    }
    Some(new.clone()).put(tx, target)?;
    // Somebody else stops its turn already.
    let is_theirs = stopped.is_none() && turns::is_stopping(tx, target)?;
    let runs = (!is_theirs && running(tx, target)?.is_some()).then_some(before);
    if !now {
        return Ok(ModelSet { running: runs, ..said(&to, account, pick, Applies::TurnEnd) });
    }
    advance(tx, target)?;
    let Some(held) = pending(tx, target)? else {
        if !new.is_made(&tx.get(target)?) {
            refuse!("model: the switch could not apply; boite thread model --thread <id> shows the current model");
        }
        return Ok(said(&to, account, pick, Applies::Now));
    };
    let (asked, stopping) = (held.card.map(|_| true), is_theirs.then_some(true));
    Ok(ModelSet { running: runs, asked, stopping, ..said(&to, account, pick, Applies::Now) })
}

/// A turn `starts` in a conversation, or a person adds to what it is about: a change that was asked for before comes too
/// late.
pub fn moved(tx: &mut Tx, thread: ThreadId, starts: bool) -> Result<()> {
    for target in concerned(tx, thread)? {
        // One that waits for no turn minds only what its target starts without it.
        if pending(tx, target)?.is_some_and(|change| !change.now || starts && target == thread) {
            give_up(tx, target)?;
        }
    }
    Ok(())
}

/// A turn is over, and what waited for that is done. Whether the turn goes on by itself, on something else.
pub fn rested(tx: &mut Tx, turn: &Turn) -> Result<bool> {
    let mut goes_on = false;
    for target in concerned(tx, turn.thread_id)? {
        let Some(mut change) = pending(tx, target)? else { continue };
        if turn.status != TurnStatus::Done && !change.now {
            // What a turn that failed or was stopped wanted is not wanted any more, nor what waited for it. A subagent
            // has no next turn by itself: its parent may have it go on once it is changed.
            if target != turn.thread_id || tx.get::<Thread>(target)?.parent_thread_id != Some(change.source) {
                give_up(tx, target)?;
                continue;
            }
            change.now = true;
            Some(change).put(tx, target)?;
        }
        goes_on |= advance(tx, target)?;
    }
    Ok(goes_on)
}

fn give_up(tx: &mut Tx, target: ThreadId) -> Result<()> {
    let Some(change) = pending(tx, target)? else { return Ok(()) };
    forget(tx, target)?;
    change.card.filter(|_| !change.approved).map_or(Ok(()), |card| asks::take_back(tx, card))
}

/// A subagent is to go on, and `why` says what cut its last turn. Whether a change comes first, which then has it go on
/// whatever becomes of it.
pub fn holds(tx: &mut Tx, target: ThreadId, why: &str) -> Result<bool> {
    let Some(change) = pending(tx, target)? else { return Ok(false) };
    Some(Change { resumes: Some(why.into()), now: true, ..change }).put(tx, target)?;
    advance(tx, target).map(|_| true)
}

/// Somebody stops a conversation: a change of it does not have it go on any more.
pub fn stays(tx: &mut Tx, target: ThreadId) -> Result<()> {
    let Some(change) = pending(tx, target)? else { return Ok(()) };
    if change.is_made(&tx.get(target)?) {
        return forget(tx, target);
    }
    Some(Change { resumes: None, stopped: None, ..change }).put(tx, target)
}

/// Does what can be done of a change now: asks for it, stops the turn it does not wait for, or makes it. Whether the
/// turn it stopped goes on.
fn advance(tx: &mut Tx, target: ThreadId) -> Result<bool> {
    let Some(mut change) = pending(tx, target)? else { return Ok(false) };
    let (Some(from), Some(to)) = (tx.find::<Thread>(change.source)?, tx.find::<Thread>(target)?) else {
        return forget(tx, target).map(|()| false);
    };
    let turn = running(tx, target)?;
    if change.stopped.is_some() && turn.is_some() {
        // Whatever becomes of the change, that turn is over first.
        return Ok(false);
    }
    if change.versions != (from.selection_version, to.selection_version) || to.archived || from.archived {
        return drop_it(tx, &change, target);
    }
    if is_beyond(tx, from.id, &to)? {
        return drop_it(tx, &change, target);
    }
    // Its account may have been signed out or taken away since, or its provider turned off.
    let is_there = |account: &Account| tx.app.providers.available().iter().any(|known| known.id == account.provider_id);
    let account = tx.find::<Account>(change.account)?.filter(|account| is_connected(account) && is_there(account));
    let Some(account) = account else { return drop_it(tx, &change, target) };
    if drafts::waits(tx, target)? || !mochis::may_run(tx, target, &account, change.pick.model.clone())? {
        return drop_it(tx, &change, target);
    }
    let own = running(tx, change.source)?;
    if !change.now && (turn.is_some() || own.is_some()) {
        return Ok(false);
    }
    let (moves, warm) = (account.id != to.account_id, card::is_warm(tx, &to));
    if !change.approved {
        if change.card.is_some() {
            return Ok(false);
        }
        let trust = Trust::of(tx, target)?;
        let known = trust.version == change.versions.1 && trust.sources.get(&from.id) == Some(&change.versions.0);
        if !known || moves || warm || card::slows(&to, &change.pick) {
            change.warned = warm && !moves;
            change.card = Some(card::draw(tx, (&from, &to), &account, &change, turn.is_some())?);
            return Some(change).put(tx, target).map(|()| false);
        }
    }
    match turn {
        // Somebody else said something that runs first, or already stops it: it is theirs to have it go on. A word that
        // keeps a cache is soon over.
        Some(turn) if turn.status == TurnStatus::Queued || turns::is_ping(&turn) || turns::is_stopping(tx, target)? => {
            Some(change).put(tx, target).map(|()| false)
        }
        Some(turn) => {
            change.stopped = Some(turn.id);
            Some(change).put(tx, target)?;
            turns::interrupt(tx, &turn).map(|()| false)
        }
        // It got long since its owner answered, who was not told what that costs.
        None if warm && !moves && !change.warned => drop_it(tx, &change, target),
        None => apply(tx, &to, change),
    }
}

fn apply(tx: &mut Tx, to: &Thread, change: Change) -> Result<bool> {
    let target = to.id;
    forget(tx, target)?;
    if change.is_made(to) {
        // The wish that its turn was stopped for was taken back.
        return let_go(tx, &change, target, false);
    }
    let Pick { model, effort, speed } = change.pick.clone();
    if change.account == to.account_id {
        let thread = tx.edit(target, |thread: &mut Thread| {
            (thread.model, thread.effort, thread.speed) = (model, effort, speed);
            thread.selection_version += 1;
        })?;
        let mut trust = Trust::of(tx, target)?;
        if trust.version != change.versions.1 {
            trust = Trust::default();
        }
        if change.trusted {
            trust.sources.insert(change.source, change.versions.0);
        }
        if !trust.sources.is_empty() {
            trust.version = thread.selection_version;
            trust.sources.entry(target).and_modify(|version| *version = thread.selection_version);
            trust.put(tx, target)?;
        }
        return let_go(tx, &change, target, true);
    }
    // Whoever was trusted was so on the account it leaves.
    Trust::forget(tx, target)?;
    let moves = UpdateParams {
        thread_id: target,
        title: None,
        account_id: Some(change.account),
        require_saved_session: false,
        expected_selection_version: None,
        model: Some(model),
        effort: Some(effort),
        speed: Some(speed),
        permission_mode: None,
    };
    let is_made = match threads::update(tx, moves) {
        Err(Error::Internal(error)) => return Err(Error::Internal(error)),
        // The new agent cannot do what the conversation is set to.
        Err(error) => {
            log!("{target} stays on its account: {}", error.problem().message);
            false
        }
        Ok(_) => true,
    };
    let_go(tx, &change, target, is_made)
}

/// A change that does not happen after all.
fn drop_it(tx: &mut Tx, change: &Change, target: ThreadId) -> Result<bool> {
    give_up(tx, target)?;
    let_go(tx, change, target, false)
}

/// The turn that a change stopped or held back goes on, on what the conversation runs on now.
fn let_go(tx: &mut Tx, change: &Change, target: ThreadId, is_made: bool) -> Result<bool> {
    let Some(thread) = tx.find::<Thread>(target)?.filter(|thread| !thread.archived) else { return Ok(false) };
    if let Some(why) = &change.resumes {
        return team::take_up(tx, &thread, why).map(|()| true);
    }
    if change.stopped.is_none() {
        return Ok(false);
    }
    let Pick { model, effort, .. } = picked(&thread);
    let (model, effort) = (model.as_deref().unwrap_or("default"), effort.as_deref().unwrap_or("default"));
    let runs = format!("{}/{model} ({effort} effort)", thread.provider_id);
    let done = if is_made {
        format!("switched your model to {runs} and stopped your last turn for it")
    } else {
        format!("stopped your last turn to switch your model, but the switch did not happen: you still run on {runs}")
    };
    let text = format!(
        "Your parent {done}. Continue your task from where it stopped: check what is already done before redoing \
         anything, then finish and end with your result."
    );
    turns::go_on(tx, target, Operation::Delegation, text, "Model switched by its parent").map(|()| true)
}

/// The owner answered the card of a change.
pub fn answered(tx: &mut Tx, card: &Question, answer: Option<QuestionAnswer>) -> Result<()> {
    let chosen = answer.and_then(|answer| answer.option_ids.into_iter().next());
    for target in concerned(tx, card.thread_id)? {
        let Some(mut change) = pending(tx, target)?.filter(|change| change.card == Some(card.id)) else { continue };
        match chosen.as_deref() {
            Some(choice @ ("once" | "allow")) => {
                (change.approved, change.trusted) = (true, choice == "allow");
                Some(change).put(tx, target)?;
                advance(tx, target)?;
            }
            _ => {
                forget(tx, target)?;
                let_go(tx, &change, target, false)?;
            }
        }
    }
    Ok(())
}

/// A core that starts trusts nobody yet.
pub fn distrust(app: &'static App) -> Result<()> {
    app.write(|tx| Trust::ids(tx)?.into_iter().try_for_each(|target| Trust::forget(tx, target)))
}

/// A conversation is put away: what was allowed to it, or about it, is not once it comes back.
pub fn put_away(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Trust::forget(tx, thread)?;
    for target in Trust::ids(tx)? {
        let mut trust = Trust::of(tx, target)?;
        if trust.sources.remove(&thread).is_some() {
            trust.put(tx, target)?;
        }
    }
    Ok(())
}
