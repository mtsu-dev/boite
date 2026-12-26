//! Where the [Operator] of a group lives: on the machine that the owner names the home of the mochis. One that is
//! elsewhere goes there. If the home has its own already, this one is a spare, and is [put away](super::away).

use super::{Answer, Hand, Said, Stand, Withdrawn, ask, away, others, relay, stand};
use crate::{
    App, Caller,
    contacts::{
        handing, is_on, list,
        operator::{self, Operator},
    },
    error::{Result, log},
    group::{self, Member, ask as machines},
    mochis, moves,
    router::Ctx,
    store::{Db, Tx},
};
use api::{
    ThreadId,
    mochis::{Builtin, EnsureParams},
    moves::MochiMoveParams,
};
use futures_util::future::join_all;

/// The machine whose Operator is on its way here.
pub const COMING: &str = "contacts:bot-coming";
/// The home that said it has its own, as `<machine>:<how often the role changed>`.
const SPARE: &str = "contacts:spare";
/// The one here was put away for that of another machine, as `<group> <machine>`.
pub const AWAY: &str = "contacts:bot-away";

/// How often the role changed so far, and to whom, as this machine remembers a home that has its own.
fn role(home: &str, rev: u64) -> String {
    format!("{home}:{rev}")
}

fn spare(db: &Db) -> Result<Option<String>> {
    db.document(SPARE)
}

/// Whether the contacts of this machine may go to the home. Its Operator goes first, unless there is one already.
pub fn lets_go(db: &Db, home: &str) -> Result<bool> {
    let rev = stand(db)?.map(|stand| stand.rev).unwrap_or_default();
    Ok(operator::living(db)?.is_none() || spare(db)? == Some(role(home, rev)))
}

/// The Operator of this machine, when it has yet to leave for the home. A spare serves its contacts until they went.
fn bound(db: &Db, home: &str) -> Result<Option<(Operator, u64)>> {
    let Some(Stand { rev, .. }) = stand(db)?.filter(|stand| stand.home.as_deref() == Some(home)) else {
        return Ok(None);
    };
    let Some(operator) = operator::living(db)?.filter(|_| is_on(db)) else { return Ok(None) };
    let serves = spare(db)? == Some(role(home, rev)) && !list(db)?.is_empty();
    let stays = serves || moves::leaving(db, operator.thread)?.is_some();
    Ok((!stays).then_some((operator, rev)))
}

/// Whether a machine is to hear again that the Operator of this one would go there.
pub fn waits(db: &Db, member: &str) -> Result<bool> {
    Ok(bound(db, member)?.is_some())
}

pub async fn meet(app: &'static App, member: &Member) -> Result<()> {
    let home = &member.card.core_id;
    let Some((operator, rev)) = app.read(|view| bound(view, home))? else { return Ok(()) };
    let is_spare = |view: &Db| Ok(spare(view)? == Some(role(home, rev)) && list(view)?.is_empty());
    if app.read(|view| is_spare(view))? {
        return away::by_itself(app, &member.card.name).await;
    }
    match ask::<machines::ContactHand>(app, member, &Hand::Bot).await? {
        Said::So(Answer { bot: Some(true), .. }) => {
            app.write(|tx| {
                tx.put_document(SPARE, &Some(role(home, rev)))?;
                // Its contacts go now, and it does once the last one went.
                tx.then(handing::settle);
                Ok(())
            })?;
            if app.read(|view| is_spare(view))? { away::by_itself(app, &member.card.name).await } else { Ok(()) }
        }
        Said::So(_) => {
            // The same move, however often this machine starts.
            let request_id = Some(format!("contacts-bot-{rev}-{}", home.get(..16).unwrap_or(home)));
            let asked = MochiMoveParams { agent_id: operator.mochi, machine: home.clone(), request_id };
            app.write(|tx| moves::queue(tx, asked).map(drop))
        }
        Said::No(why) => {
            log!(Info, "contacts: the Contacts mochi stays here for now ({why})");
            Ok(())
        }
        Said::Nothing => Ok(()),
    }
}

/// The home said that it has its own.
pub fn is_spare(tx: &mut Tx, Stand { home, rev, .. }: &Stand) -> Result<()> {
    tx.put_document(SPARE, &home.as_ref().map(|home| role(home, *rev)))
}

/// If the Operator of this machine should live elsewhere, that machine is asked now.
pub fn look(tx: &mut Tx) -> Result<()> {
    let Some(home) = stand(tx)?.and_then(|stand| stand.home) else { return Ok(()) };
    if bound(tx, &home)?.is_some() && home != tx.app.keys.id { group::call(tx, &home) } else { Ok(()) }
}

/// A turn is over. A spare that was at work goes now.
pub fn rested(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let is_spare = spare(tx)?.is_some() && operator::is_it(tx, thread)?;
    if is_spare { look(tx) } else { Ok(()) }
}

/// The group changed, or who has an Operator in it.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let has_one = operator::living(tx)?.is_some();
    if !has_one && spare(tx)?.is_some() {
        tx.put_document(SPARE, &None::<String>)?;
    }
    look(tx)?;
    if let Some(coming) = tx.document::<Option<String>>(COMING)? {
        let is_home = stand(tx)?.is_some_and(|stand| stand.home.as_ref() == Some(&tx.app.keys.id));
        if has_one {
            tx.put_document(COMING, &None::<String>)?;
        } else if is_home && is_on(tx) && !others(tx, tx.app)?.contains(&coming) {
            tx.then(|app| {
                if app.contacts.is_up.get().is_some() {
                    drop(host::task::spawn(begin(app)))
                }
            });
        }
    }
    relay::settle(tx)
}

/// What the Boite before this one knew of it.
pub fn take_over(tx: &mut Tx, away: Option<String>, coming: Option<String>, withdrawn: &Vec<Withdrawn>) -> Result<()> {
    tx.put_document(AWAY, &away)?;
    tx.put_document(COMING, &coming)?;
    tx.put_document(relay::WITHDRAWN, withdrawn)
}

/// The machine that sent one left before it came: the group is not left without.
async fn begin(app: &'static App) {
    let asked = EnsureParams { kind: Builtin::Contacts, name: None, selection: None };
    let made = mochis::ensure(Ctx { app, caller: Caller::Core, client: 0 }, asked).await;
    let told = app.write(|tx| tx.put_document(COMING, &None::<String>));
    if let Err(error) = made.map(drop).and(told) {
        log!("contacts: no Contacts mochi could start here ({})", error.problem().message);
    }
}

/// One is on its way from another machine. Whether this one has its own.
pub fn coming(tx: &mut Tx, from: &Member) -> Result<bool> {
    let has_one = operator::living(tx)?.is_some();
    if !has_one {
        tx.put_document(COMING, &Some(&from.card.core_id))?;
    }
    Ok(has_one)
}

/// The machine that has the one of the group, where that of this machine was put away for it.
pub async fn elsewhere(app: &'static App) -> Result<Option<String>> {
    let read = |view: &Db| Ok((stand(view)?, group::others(view, app)?, view.document::<Option<String>>(AWAY)?));
    let (stand, others, mark) = app.read(|view| read(view))?;
    if let Some(Stand { group, home, .. }) = stand.filter(|stand| stand.home.as_ref() != Some(&app.keys.id)) {
        let left_for = mark.as_deref().and_then(|mark| mark.split_once(' ')).filter(|(of, _)| *of == group);
        let runner = left_for.map(|(_, id)| home.as_deref().unwrap_or(id));
        if let Some(there) = others.iter().find(|other| Some(other.card.core_id.as_str()) == runner) {
            return Ok(Some(there.card.name.clone()));
        }
        let asked = others.iter().filter(|other| home.as_ref().is_none_or(|home| *home == other.card.core_id));
        let said = join_all(asked.map(async |other| away::has_one(app, other).await.then(|| other.card.name.clone())));
        if let Some(name) = said.await.into_iter().flatten().next() {
            return Ok(Some(name));
        }
    }
    if mark.is_some() {
        app.write(|tx| tx.put_document(AWAY, &None::<String>))?;
    }
    Ok(None)
}
