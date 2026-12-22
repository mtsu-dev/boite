//! An agent changes what a conversation runs on: its own, that of a subagent, or another it may write to.
//!
//! A model of another agent runs on another account, so in a new session that is told the conversation.
//!
//! A change waits for the turns of both ends to be over, and for the owner to approve it on a card in the conversation
//! that asked. It is the document `model/<target>`: a selection that somebody else makes meanwhile, or a turn that
//! starts, puts an end to it.

use crate::{
    asks::{self, Draw},
    error::{Error, Result, log, refuse},
    mochis,
    providers::{AuthKind, models},
    router::Ctx,
    store::{Db, Tx, View},
    talk, threads, turns,
};
use api::{
    AccountId, QuestionId, ThreadId, TurnId,
    accounts::{Account, AccountStatus},
    agent::{Applies, ModelSet, Pick, SetModelParams},
    providers::Model,
    questions::{Question, QuestionAnswer, QuestionOption},
    threads::{Thread, UpdateParams},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A context of this many tokens is dear to read again.
const DEAR: u64 = 100_000;
/// How long a provider keeps what it read, in milliseconds.
const WARM: i64 = 3_600_000;

const UNLISTED: &str = "model: name an exact provider/model listed for a connected account (boite delegate models)";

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
/// makes ends it.
#[derive(Default, Serialize, Deserialize)]
struct Trust {
    version: u64,
    sources: HashMap<ThreadId, u64>,
}

fn key(target: ThreadId) -> String {
    format!("model/{target}")
}

fn pending(db: &Db, target: ThreadId) -> Result<Option<Change>> {
    db.document(&key(target))
}

fn forget(tx: &mut Tx, target: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM documents WHERE id = ?1", [key(target)]).map(drop)
}

/// The conversations that a change of this one, or by this one, waits for.
fn concerned(db: &Db, thread: ThreadId) -> Result<Vec<ThreadId>> {
    let sql = "SELECT substr(id, 7) FROM documents WHERE id = 'model/' || ?1
                OR id LIKE 'model/%' AND data ->> 'source' = ?1";
    db.all(sql, [thread], |row| row.get(0))
}

pub async fn set(ctx: Ctx, asked: SetModelParams) -> Result<ModelSet> {
    let SetModelParams { thread_id: source, target, model, account, effort, now } = asked;
    let (app, target, now) = (ctx.app, target.unwrap_or(source), now == Some(true));
    let thread = app.read(|view| view.get::<Thread>(target))?;
    if model.is_none() && account.is_some() {
        refuse!("account: name the provider/model to run on that account");
    }
    let account = app.read(|view| place(view, &thread, model.as_deref(), account))?;
    if model.is_none() && effort.is_none() {
        if now {
            refuse!("now: name the model or effort to switch to");
        }
        return Ok(said(&thread, &account, picked(&thread), Applies::Current));
    }
    let provider = app.providers.get(&account.provider_id)?;
    let mut listed = match app.read(|view| models::offered(view, &provider, account.id))? {
        Some(listed) => listed,
        None => models::read(app, account.clone(), false).await?.models.read()?,
    };
    if let (Some(own), Some(_), true) = (&thread.model, &effort, account.id == thread.account_id)
        && let Some(held) = models::hold(app, &account, own).await?
    {
        listed = held.models.read()?;
    }
    let pick = pick(&thread, &account, &listed, model.as_deref(), effort)?;
    app.write_for(ctx.caller, Some(ctx.client), |tx| change(tx, source, target, &account, pick, now))
}

/// The account a model runs on: that of the conversation for a model of its agent. For one of another agent, the
/// account that is named, or the only one that can: nobody guesses who pays.
fn place(view: &View, thread: &Thread, model: Option<&str>, named: Option<AccountId>) -> Result<Account> {
    let (provider, model) = model.and_then(|model| model.split_once('/')).unwrap_or((&thread.provider_id, ""));
    if provider == thread.provider_id {
        if named.is_some_and(|named| named != thread.account_id) {
            let own = thread.account_id;
            refuse!("account: models of {provider} stay on this thread's account {own}; omit account");
        }
        return view.get(thread.account_id);
    }
    if !view.app.providers.available().iter().any(|known| known.id == provider) {
        refuse!("{UNLISTED}");
    }
    let mut usable = view.rows::<Account>("WHERE provider = ?1 ORDER BY rowid", [provider])?;
    let can =
        |account: &Account| Ok(is_connected(account) && mochis::may_run(view, thread.id, account, Some(model.into()))?);
    let can = usable.iter().map(can).collect::<Result<Vec<_>>>()?;
    let mut can = can.into_iter();
    usable.retain(|_| can.next() == Some(true));
    let ids = || usable.iter().map(|account| account.id.to_string()).collect::<Vec<_>>().join(", ");
    match (named, &usable[..]) {
        (Some(named), _) => match usable.iter().find(|account| account.id == named) {
            Some(account) => Ok(account.clone()),
            None => refuse!(
                "account: expected a connected {provider} account this thread may use: {}",
                if usable.is_empty() { "none".into() } else { ids() }
            ),
        },
        (None, [only]) => Ok(only.clone()),
        (None, []) => refuse!("account: {provider} has no connected account this thread may use"),
        (None, several) => refuse!(
            "account: {provider} has {} connected accounts this thread may use; name one: {}",
            several.len(),
            ids()
        ),
    }
}

fn is_connected(account: &Account) -> bool {
    !matches!(account.status, AccountStatus::Unauthenticated | AccountStatus::Error)
}

fn picked(thread: &Thread) -> Pick {
    Pick { model: thread.model.clone(), effort: thread.effort.clone(), speed: thread.speed.clone() }
}

fn said(thread: &Thread, account: &Account, pick: Pick, when: Applies) -> ModelSet {
    let provider_id = account.provider_id.clone();
    ModelSet { thread_id: thread.id, provider_id, account_id: account.id, pick, when, running: None, asked: None }
}

/// What a conversation would run on, of what its account lists.
fn pick(
    thread: &Thread,
    account: &Account,
    listed: &[Model],
    model: Option<&str>,
    effort: Option<String>,
) -> Result<Pick> {
    let is_it = |known: &&Model| match model {
        Some(asked) => asked.split_once('/') == Some((&*account.provider_id, &*known.id)),
        None => thread.model.as_ref().map_or(known.default, |own| *own == known.id),
    };
    let is_own = |model: &Model| account.id == thread.account_id && thread.model.as_ref() == Some(&model.id);
    // An older model is only for the conversation that is on it.
    let Some(model) = listed.iter().find(is_it).filter(|model| !model.legacy || is_own(model)) else {
        refuse!("{UNLISTED}");
    };
    let same = is_own(model);
    let effort = effort.or_else(|| thread.effort.clone().filter(|_| same));
    let levels = model.effort.iter().flat_map(|effort| &effort.levels);
    if effort.is_some() && !levels.into_iter().any(|level| Some(&level.id) == effort.as_ref()) {
        refuse!("effort: expected a level listed for this model");
    }
    let speed = thread.speed.clone().filter(|speed| model.speeds.iter().any(|known| known.id == *speed));
    Ok(Pick { model: Some(model.id.clone()), effort, speed })
}

fn running(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    Ok(turns::active(db, thread)?.into_iter().next())
}

fn change(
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
    let new = Change {
        source,
        versions,
        pick: pick.clone(),
        account: account.id,
        now,
        stopped: None,
        card: None,
        approved: false,
    };
    tx.put_document(&key(target), &new)?;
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
        let trust = tx.document::<Trust>(&format!("trusts/{target}"))?;
        let known = trust.version == change.versions.1 && trust.sources.get(&from.id) == Some(&change.versions.0);
        if !known || account.id != to.account_id || is_warm(tx, &to) || to.speed != change.pick.speed {
            change.card = Some(card(tx, &from, &to, &account, &change, turn.is_some())?);
            return tx.put_document(&key(target), &change).map(|()| false);
        }
        change.approved = true;
    }
    match turn {
        // Somebody else said something that runs first.
        Some(turn) if turn.status == TurnStatus::Queued => tx.put_document(&key(target), &change).map(|()| false),
        Some(turn) => {
            change.stopped = Some(turn.id);
            tx.put_document(&key(target), &change)?;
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
    let trusts = format!("trusts/{target}");
    if change.account == to.account_id {
        let thread = tx.edit(target, |thread: &mut Thread| {
            (thread.model, thread.effort, thread.speed) = (model, effort, speed);
            thread.selection_version += 1;
        })?;
        let mut trust = tx.document::<Trust>(&trusts)?;
        if trust.version == change.versions.1 && !trust.sources.is_empty() {
            trust.version = thread.selection_version;
            trust.sources.entry(target).and_modify(|version| *version = thread.selection_version);
            tx.put_document(&trusts, &trust)?;
        }
    } else {
        // Whoever was trusted was so on the account it leaves.
        tx.execute("DELETE FROM documents WHERE id = ?1", [trusts])?;
        let moves = UpdateParams {
            thread_id: target,
            title: None,
            account_id: Some(change.account),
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
    thread.context.as_ref().is_some_and(|context| context.tokens > DEAR && tx.now.0 - context.at.0 < WARM)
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
                tx.put_document(&key(target), &change)?;
                advance(tx, target)?;
            }
            _ => forget(tx, target)?,
        }
    }
    Ok(())
}

fn trust(tx: &mut Tx, target: ThreadId, change: &Change) -> Result<()> {
    let name = format!("trusts/{target}");
    let mut trust = tx.document::<Trust>(&name)?;
    if trust.version != change.versions.1 {
        trust = Trust { version: change.versions.1, sources: HashMap::new() };
    }
    trust.sources.insert(change.source, change.versions.0);
    tx.put_document(&name, &trust)
}
