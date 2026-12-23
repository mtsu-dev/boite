//! The change of what a conversation runs on, from the moment an agent asked for it.
//!
//! It waits for the turns of both ends to be over, and for the owner to approve it on a card in the conversation that
//! asked. It is the document `model/<target>`: a selection that somebody else makes meanwhile, or a turn that starts,
//! puts an end to it.

use super::model::{is_connected, picked, said};
use crate::{
    App,
    asks::{self, Draw},
    error::{Error, Result, log, refuse},
    mochis,
    providers::AuthKind,
    store::{Db, Document, Tx},
    talk, threads, turns,
};
use api::{
    AccountId, QuestionId, ThreadId, TurnId,
    accounts::Account,
    agent::{Applies, ModelSet, Pick},
    questions::{Question, QuestionAnswer, QuestionOption},
    threads::{Thread, UpdateParams},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};

/// A context of this many tokens is dear to read again.
const DEAR: u64 = 100_000;

/// How long a provider keeps what it read.
const WARM: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Serialize, Deserialize)]
struct Change {
    source: ThreadId,
    /// The choices of both ends when it was asked for.
    versions: (u64, u64),
    pick: Pick,
    /// Where that runs.
    account: AccountId,
    /// Does not wait for the turn of the target to end by itself.
    now: bool,
    /// The turn it stopped, which goes on afterwards.
    stopped: Option<TurnId>,
    card: Option<QuestionId>,
    approved: bool,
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

pub fn change(
    tx: &mut Tx,
    source: ThreadId,
    target: ThreadId,
    account: &Account,
    pick: Pick,
    now: bool,
) -> Result<ModelSet> {
    let (from, to) = (tx.get::<Thread>(source)?, tx.get::<Thread>(target)?);
    let child = to.parent_thread_id == Some(source);
    if source != target && !child && talk::refusal(tx, source, &to)?.is_some() {
        refuse!("target: expected a reachable local thread");
    }
    if now && !child {
        refuse!(
            "now: expected a direct delegate of this thread as the target; for this thread or another, the change \
             waits for the turns to end"
        );
    }
    if running(tx, source)?.is_none_or(|turn| turn.status != TurnStatus::Running) {
        refuse!("threadId: request a model during a running turn");
    }
    for thread in [&from, &to] {
        let Some(turn) = running(tx, thread.id)? else { continue };
        let busy = match turn.execution.operation {
            _ if turn.status == TurnStatus::Queued => Some("a turn is queued"),
            Some(Operation::Compact) => Some("a compaction is running"),
            _ => None,
        };
        if let Some(busy) = busy {
            refuse!("threadId: wait for a regular turn ({}: {busy}); ask again once it ends", thread.id);
        }
        if turn.execution.selection_version != thread.selection_version {
            refuse!("threadId: wait for a successful turn on the current selection");
        }
    }
    if !mochis::may_run(tx, target, account, pick.model.clone())? {
        refuse!("model: a mochi runs only on the models its settings allow");
    }
    if let Some(held) = pending(tx, target)? {
        if held.source != source || held.card.is_some() {
            refuse!("target: another model request is pending");
        }
        forget(tx, target)?;
    }
    let before = picked(&to);
    if (account.id, &pick.model, &pick.effort) == (to.account_id, &before.model, &before.effort) {
        return Ok(said(&to, account, before, Applies::Unchanged));
    }
    let versions = (from.selection_version, to.selection_version);
    let new = Some(Change {
        source,
        versions,
        pick: pick.clone(),
        account: account.id,
        now,
        stopped: None,
        card: None,
        approved: false,
    });
    new.put(tx, target)?;
    let runs = running(tx, target)?.map(|_| before);
    if !now {
        return Ok(ModelSet { running: runs, ..said(&to, account, pick, Applies::TurnEnd) });
    }
    advance(tx, target)?;
    let asked = pending(tx, target)?.and_then(|change| change.card).map(|_| true);
    Ok(ModelSet { running: runs, asked, ..said(&to, account, pick, Applies::Now) })
}

/// A turn starts in a conversation: what was to change before it comes too late.
pub fn moved(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    for target in concerned(tx, thread)? {
        // One that does not wait for turns does not mind those of whoever asked for it.
        if pending(tx, target)?.is_some_and(|change| target == thread || !change.now) {
            give_up(tx, target)?;
        }
    }
    Ok(())
}

/// A turn is over, and what waited for that is done. Whether the turn goes on by itself, on something else.
pub fn rested(tx: &mut Tx, turn: &Turn) -> Result<bool> {
    let mut goes_on = false;
    for target in concerned(tx, turn.thread_id)? {
        let Some(change) = pending(tx, target)? else { continue };
        // What a turn that failed or was stopped wanted is not wanted any more, except of a subagent.
        if change.source == turn.thread_id && turn.status != TurnStatus::Done && !change.now {
            give_up(tx, target)?;
            continue;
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

/// Does what can be done of a change now: asks for it, stops the turn it does not wait for, or makes it. Whether the
/// turn it stopped goes on.
fn advance(tx: &mut Tx, target: ThreadId) -> Result<bool> {
    let Some(mut change) = pending(tx, target)? else { return Ok(false) };
    let (Some(from), Some(to)) = (tx.find::<Thread>(change.source)?, tx.find::<Thread>(target)?) else {
        return forget(tx, target).map(|()| false);
    };
    if change.versions != (from.selection_version, to.selection_version) || to.archived || from.archived {
        return give_up(tx, target).map(|()| false);
    }
    // Its account may have been signed out or taken away since.
    let account = tx.find::<Account>(change.account)?.filter(is_connected);
    let Some(account) = account else { return give_up(tx, target).map(|()| false) };
    if !mochis::may_run(tx, target, &account, change.pick.model.clone())? {
        return give_up(tx, target).map(|()| false);
    }
    let turn = running(tx, target)?;
    let own = running(tx, change.source)?;
    if !change.now && (turn.is_some() || own.is_some()) {
        return Ok(false);
    }
    if !change.approved {
        if change.card.is_some() {
            return Ok(false);
        }
        let trust = Trust::of(tx, target)?;
        let known = trust.version == change.versions.1 && trust.sources.get(&from.id) == Some(&change.versions.0);
        if !known || account.id != to.account_id || is_warm(tx, &to) || to.speed != change.pick.speed {
            change.card = Some(card(tx, &from, &to, &account, &change, turn.is_some())?);
            return Some(change).put(tx, target).map(|()| false);
        }
        change.approved = true;
    }
    match turn {
        // Somebody else said something that runs first.
        Some(turn) if turn.status == TurnStatus::Queued => Some(change).put(tx, target).map(|()| false),
        Some(turn) => {
            change.stopped = Some(turn.id);
            Some(change).put(tx, target)?;
            turns::stop(tx, &turn).map(|()| false)
        }
        None => apply(tx, &to, change),
    }
}

fn apply(tx: &mut Tx, to: &Thread, change: Change) -> Result<bool> {
    let target = to.id;
    forget(tx, target)?;
    let Pick { model, effort, speed } = change.pick;
    let runs = format!("{} ({} effort)", model.as_deref().unwrap_or("default"), effort.as_deref().unwrap_or("default"));
    let mut done = format!("switched your model to {runs} and stopped your last turn for it");
    if change.account == to.account_id {
        let thread = tx.edit(target, |thread: &mut Thread| {
            (thread.model, thread.effort, thread.speed) = (model, effort, speed);
            thread.selection_version += 1;
        })?;
        let mut trust = Trust::of(tx, target)?;
        if trust.version == change.versions.1 && !trust.sources.is_empty() {
            trust.version = thread.selection_version;
            trust.sources.entry(target).and_modify(|version| *version = thread.selection_version);
            trust.put(tx, target)?;
        }
    } else {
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
        match threads::update(tx, moves) {
            Err(Error::Internal(error)) => return Err(Error::Internal(error)),
            // The new agent cannot do what the conversation is set to. The turn that was stopped goes on where it was.
            Err(error) => {
                log!("{target} stays on its account: {}", error.problem().message);
                done = "stopped your last turn to switch your model, which was not possible".into();
            }
            Ok(_) => {}
        }
    }
    if change.stopped.is_none() {
        return Ok(false);
    }
    let text = format!(
        "Your parent {done}. Continue your task from where it stopped: check what is already done before redoing \
         anything, then finish and end with your result."
    );
    turns::go_on(tx, target, Operation::Delegation, text, "Model switched by its parent").map(|()| true)
}

/// Whether another choice has the agent read a long conversation again, and pay for it.
fn is_warm(tx: &Tx, thread: &Thread) -> bool {
    thread.context.as_ref().is_some_and(|context| context.tokens > DEAR && tx.now - context.at < WARM)
}

/// The owner says whether a change is made, in the conversation whose agent wants it.
fn card(tx: &mut Tx, from: &Thread, to: &Thread, account: &Account, change: &Change, runs: bool) -> Result<QuestionId> {
    let (pick, before, moves) = (&change.pick, picked(to), account.id != to.account_id);
    let (warm, slower) = (is_warm(tx, to), to.speed != pick.speed);
    let (place, when) = (
        if from.id == to.id { "this conversation".into() } else { format!("\"{}\" ({})", to.title, to.id) },
        match (change.now, runs) {
            (true, true) => "now, stopping its running turn and continuing it on the new model",
            (true, false) => "now",
            _ => "from the next turn",
        },
    );
    let effort = |pick: &Pick| pick.effort.clone().unwrap_or_else(|| "default".into());
    let label = |provider: &str, pick: &Pick| {
        let speed = pick.speed.as_ref().map(|speed| format!(", {speed}")).unwrap_or_default();
        format!("{provider}/{} ({} effort{speed})", pick.model.as_deref().unwrap_or("default"), effort(pick))
    };
    let mut text = if before.model == pick.model && !moves {
        format!("Change effort from {} to {} in {place} {when}?", effort(&before), effort(pick))
    } else {
        let on = if moves { format!(" on account \"{}\" ({})", account.label, account.id) } else { String::new() };
        let (old, new) = (label(&to.provider_id, &before), label(&account.provider_id, pick));
        format!("Switch {place} from {old} to {new}{on} {when}?")
    };
    if moves {
        text.push_str(
            " A new session starts on that account with context from this conversation, and its usage counts there.",
        );
        if tx.app.providers.get(&account.provider_id)?.auth.kind == AuthKind::ApiKey {
            text.push_str(" That account is billed per token.");
        }
    }
    if warm {
        text.push_str(" The next turn may resend the entire conversation without its prompt cache.");
    }
    if slower {
        text.push_str(" This model cannot keep the current speed.");
    }
    let option = |id: &str, label: &str, about: Option<&str>| QuestionOption {
        id: id.into(),
        label: label.into(),
        description: about.map(Into::into),
    };
    let mut options = vec![option("refuse", "Keep current settings", None), option("once", "Approve once", None)];
    if (from.id == to.id || to.parent_thread_id == Some(from.id)) && !warm && !slower && !moves {
        let about = "Only for this agent and target, until you pick again.";
        options.push(option("allow", "Allow future model and effort changes", Some(about)));
    }
    asks::draw(tx, from.id, Draw { text, options, model_switch: Some(true), ..Draw::default() })
}

/// The owner answered the card of a change.
pub fn answered(tx: &mut Tx, card: &Question, answer: Option<QuestionAnswer>) -> Result<()> {
    let chosen = answer.and_then(|answer| answer.option_ids.into_iter().next());
    for target in concerned(tx, card.thread_id)? {
        let Some(mut change) = pending(tx, target)?.filter(|change| change.card == Some(card.id)) else { continue };
        match chosen.as_deref() {
            Some(choice @ ("once" | "allow")) => {
                if choice == "allow" {
                    trust(tx, target, &change)?;
                }
                change.approved = true;
                Some(change).put(tx, target)?;
                advance(tx, target)?;
            }
            _ => forget(tx, target)?,
        }
    }
    Ok(())
}

fn trust(tx: &mut Tx, target: ThreadId, change: &Change) -> Result<()> {
    let mut trust = Trust::of(tx, target)?;
    if trust.version != change.versions.1 {
        trust = Trust { version: change.versions.1, sources: HashMap::new() };
    }
    trust.sources.insert(change.source, change.versions.0);
    trust.put(tx, target)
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
