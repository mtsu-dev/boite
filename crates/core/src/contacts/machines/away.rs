//! Putting away an [Operator] that the group does not use, for another machine has one. The one that the group uses is
//! never put away: its owner begins it again. All is asked of the others first, and looked at once more as it goes.

use super::{Answer, Hand, Said, Stand, ask, home, others, stand};
use crate::{
    App, Caller,
    contacts::{
        handing, list,
        operator::{self, Operator},
        requests::{Kept, all, keep},
    },
    error::{Error, Result, log, refuse},
    group::{self, Member, ask as machines},
    mochis::{self, Mochi},
    moves,
    router::Ctx,
    store::{Db, Tx},
};
use api::{
    MochiId,
    contacts::{Direction, Outcome, Stage},
    mochis::Profile,
};
use futures_util::future::join_all;

/// Held while one is put away: this machine says then that it has none.
pub type Live = tokio::sync::Mutex<()>;

#[derive(Clone, Copy, PartialEq)]
enum By {
    Owner,
    /// Without cutting a turn short.
    Itself,
}

fn stays<T>(why: &str) -> Result<T> {
    refuse!({ "field": "status", "expected": ["active", "paused"] }, "agents.profile.save: {why}")
}

/// Whether one lives here, and is not on its way out: two machines never put away the last two.
pub fn holds(tx: &Tx) -> Result<bool> {
    Ok(operator::living(tx)?.is_some() && tx.app.contacts.leaving.try_lock().is_ok())
}

pub async fn has_one(app: &'static App, member: &Member) -> bool {
    let said = ask::<machines::ContactHand>(app, member, &Hand::Holds).await;
    matches!(said, Ok(Said::So(Answer { bot: Some(true), .. })))
}

/// Its owner has no use for it. `seen` is how they read it last.
pub async fn put_away(ctx: Ctx, mochi: MochiId, seen: Option<u64>) -> Result<Profile> {
    go(ctx, mochi, seen, By::Owner).await
}

/// A spare goes once it has nothing more to do here.
pub async fn by_itself(app: &'static App, home: &str) -> Result<()> {
    let at_rest = |view: &Db, one: &Operator| Ok::<_, Error>(moves::at_work(view, one.thread)?.is_none());
    let spare = app.read(|view| match operator::living(view)? {
        Some(one) if at_rest(view, &one)? => Ok(Some(one.mochi)),
        _ => Ok(None),
    })?;
    let Some(mochi) = spare else { return Ok(()) };
    match go(Ctx { app, caller: Caller::Core, client: 0 }, mochi, None, By::Itself).await {
        Ok(gone) => log!("contacts: {home} runs the group's Contacts mochi; {} here was archived", gone.own.name),
        Err(error) => log!(Info, "contacts: the Contacts mochi stays here for now ({})", error.problem().message),
    }
    Ok(())
}

async fn go(Ctx { app, caller, client }: Ctx, mochi: MochiId, seen: Option<u64>, by: By) -> Result<Profile> {
    let (name, before) = app.read(|view| Ok((view.get::<Mochi>(mochi)?.name().to_owned(), stand(view)?)))?;
    let Ok(_leaving) = app.contacts.leaving.try_lock() else {
        return stays(&format!("{name} is being put away already; wait for it"));
    };
    let only = format!("{name} is the group's Contacts mochi");
    let Some(before) = before else { return stays(&format!("{only}: this machine is in no group")) };
    let runners = match &before.home {
        Some(home) if *home == app.keys.id => {
            return stays(&format!("{only} on its Mochis machine; pause or reset it"));
        }
        Some(home) => {
            meet(app, &name, home, &before).await?;
            handing::all(app).await;
            give_back(app, &before).await?;
            vec![home.clone()]
        }
        None => runners(app, &name, &only).await?,
    };
    app.write_for(caller, Some(client), |tx| {
        if stand(tx)?.as_ref() != Some(&before) {
            stays(&format!("the group or its Mochis machine changed while {name} was being put away; try again"))?;
        }
        let there = others(tx, app)?;
        let Some(runner) = runners.iter().find(|id| there.contains(id)) else {
            return stays(&format!(
                "the machine that runs the group's Contacts mochi left the group while {name} was being put away; it \
                 stays"
            ));
        };
        let Some(one) = operator::living(tx)?.filter(|one| one.mochi == mochi) else {
            return stays(&format!("{name} is no longer this machine's Contacts mochi"));
        };
        if by == By::Itself && moves::at_work(tx, one.thread)?.is_some() {
            stays(&format!("{name} is at work; it goes once its turn ended"))?;
        }
        check_others(tx, app, &name)?;
        match &before.home {
            Some(home) => check_served(tx, app, &name, home)?,
            None => check_alone(tx, &name)?,
        }
        tx.put_document(home::AWAY, &Some(format!("{} {runner}", before.group)))?;
        mochis::archive(tx, mochi, seen)
    })
}

/// The home is to have its own.
async fn meet(app: &'static App, name: &str, home: &str, before: &Stand) -> Result<()> {
    let Ok(member) = app.read(|view| group::member(view, home)) else {
        return stays("the group's Mochis machine is not listed here yet; try again in a moment");
    };
    let host = &member.card.name;
    let why = match ask::<machines::ContactHand>(app, &member, &Hand::Bot).await {
        Ok(Said::So(Answer { bot: Some(true), .. })) => return app.write(|tx| home::is_spare(tx, before)),
        Ok(Said::So(_)) => {
            return stays(&format!("{host} holds no Contacts mochi yet; {name} moves there by itself"));
        }
        Ok(Said::No(why)) => why,
        Ok(Said::Nothing) => "its contacts are off".into(),
        Err(error) => error.problem().message,
    };
    stays(&format!("{host} did not answer ({why}); {name} stays until it says it holds a Contacts mochi"))
}

/// What the agents of other machines asked while this one was the home, and still waits for the Operator.
fn is_theirs(app: &App, Kept { shown, .. }: &Kept) -> bool {
    let waits = shown.status == Outcome::Pending && shown.stage == Some(Stage::Bot) && shown.core_id.is_empty();
    waits && shown.direction == Direction::Out && shown.from.core_id != app.keys.id
}

/// Their machines take that back, and offer it to the home of now.
async fn give_back(app: &'static App, before: &Stand) -> Result<()> {
    let (asked, others) = app.read(|view| Ok((all(view)?, group::others(view, app)?)))?;
    let taken = join_all(asked.iter().filter(|one| is_theirs(app, one)).map(async |one| {
        let member = others.iter().find(|other| other.card.core_id == one.shown.from.core_id)?;
        let hand = Hand::Reoffer { id: one.shown.id.clone() };
        let said = ask::<machines::ContactHand>(app, member, &hand).await;
        matches!(said, Ok(Said::So(Answer { ok: true, .. }))).then_some(&one.shown.id)
    }));
    let taken: Vec<_> = taken.await.into_iter().flatten().collect();
    if taken.is_empty() {
        return Ok(());
    }
    app.write(|tx| {
        // The role may be back here, and what they asked with it.
        if stand(tx)?.as_ref() != Some(before) {
            return Ok(());
        }
        let mut requests = all(tx)?;
        requests.retain(|one| !(is_theirs(app, one) && taken.contains(&&one.shown.id)));
        keep(tx, requests)
    })
}

/// Where the owner named no home: the machines that have one, if nothing here needs this one.
async fn runners(app: &'static App, name: &str, only: &str) -> Result<Vec<String>> {
    let others = app.read(|view| {
        check_others(view, app, name)?;
        check_alone(view, name)?;
        group::others(view, app)
    })?;
    let said =
        join_all(others.iter().map(async |other| has_one(app, other).await.then(|| other.card.core_id.clone()))).await;
    let runners: Vec<_> = said.into_iter().flatten().collect();
    if runners.is_empty() {
        stays(&format!("{only}: no other machine of the group that answers runs one; pause or reset it"))?;
    }
    Ok(runners)
}

/// What other machines asked while this one was the home, and that they did not take back.
fn check_others(db: &Db, app: &App, name: &str) -> Result<()> {
    let others = others(db, app)?;
    let is_theirs = |Kept { shown, .. }: &Kept| {
        let is_open = shown.direction == Direction::Out && shown.status == Outcome::Pending;
        is_open && others.contains(&shown.from.core_id)
    };
    match all(db)?.iter().filter(|one| is_theirs(one)).count() {
        0 => Ok(()),
        1 => stays(&format!("1 ask another machine of the group filed here still waits on {name}; let them end first")),
        n => {
            stays(&format!("{n} asks another machine of the group filed here still wait on {name}; let them end first"))
        }
    }
}

/// Who is still here goes to the home first.
fn check_served(db: &Db, app: &App, name: &str, home: &str) -> Result<()> {
    let mut contacts = vec![];
    for known in list(db)? {
        let why = handing::why(db, app, &known.core_id)?;
        contacts.push(why.map_or_else(|| known.name.clone(), |why| format!("{} ({why})", known.name)));
    }
    if contacts.is_empty() {
        return Ok(());
    }
    let (contacts, host) = (contacts.join(", "), group::member(db, home)?.card.name);
    stays(&format!("{name} still serves {contacts}, which did not move to {host} yet; it stays until they do"))
}

fn check_alone(db: &Db, name: &str) -> Result<()> {
    let contacts = names(db)?;
    if !contacts.is_empty() {
        stays(&format!(
            "{name} serves {contacts} here, and with no Mochis machine they stay on this machine; pause or reset it"
        ))?;
    }
    if all(db)?.iter().any(|one| one.shown.status == Outcome::Pending) {
        stays(&format!("requests still wait on {name}; let them end first"))?;
    }
    Ok(())
}

fn names(db: &Db) -> Result<String> {
    Ok(list(db)?.iter().map(|known| known.name.as_str()).collect::<Vec<_>>().join(", "))
}
