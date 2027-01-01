//! What a person changed of a mochi that is here already while they went back to the Boite before this one. It is the last
//! thing they did, so it counts, whatever became of it here. What they left alone there stays as it is here.

use super::{
    Former, Household, Mochi, builtin, former::Past, household, mail, pass, put_household, remote, routines, settings,
    triggers,
};
use crate::{
    agent,
    error::Result,
    import::{Kind, Since},
    moves,
    store::{Db, Row, Tx},
    team, threads,
};
use api::{
    MochiId, RoutineId,
    accounts::Account,
    mails::Mailbox,
    mochis::{Config, Draft, Profile, Selection, Standing},
    remote::Access,
    routines::Routine,
    threads::{ArchiveParams, Thread, TitleSource},
    triggers::Trigger,
};
use std::{collections::HashMap, fmt::Display, path::PathBuf, str::FromStr};

pub fn changed(tx: &mut Tx, former: Former, since: &Since) -> Result<()> {
    let Former { profile, config, routines, brain, grants, remotes, triggers, mailboxes, habits, .. } = former;
    let id = profile.id;
    let Some(mochi) = tx.find::<Mochi>(id)? else { return Ok(()) };
    if since.has(Kind::Row, "agents:account-grants") {
        let household = household(tx)?;
        put_household(tx, &Household { grants, ..household })?;
    }
    who(tx, mochi, There { profile, config, brain }, since)?;
    let has_moved = |kind, thing: &dyn Display| since.has(kind, format!("{id}/{thing}"));
    // What reads a mailbox comes after it, and goes before it.
    for former in mailboxes {
        if has_moved(Kind::Mailbox, &former.mailbox.id) {
            mail::changed(tx, former)?;
        }
    }
    for former in triggers {
        let trigger = former.trigger.id;
        let (is_other, opens) = (has_moved(Kind::Trigger, &trigger), since.opens_trigger(trigger));
        if is_other || opens {
            triggers::changed(tx, former, is_other, opens)?;
        }
    }
    for former in remotes {
        let access = former.access.id;
        let (is_other, opens) = (has_moved(Kind::Remote, &access), since.opens_remote(access));
        if is_other || opens {
            remote::changed(tx, former, is_other, opens)?;
        }
    }
    let mut past = habits.past.into_iter().collect::<HashMap<RoutineId, Past>>();
    for routine in routines {
        if has_moved(Kind::Routine, &routine.id) {
            routines::changed(tx, &routine, past.remove(&routine.id))?;
        }
    }
    gone(tx, id, since)
}

/// What its person took from it there. One that another mochi has here stays with that one.
fn gone(tx: &mut Tx, id: MochiId, since: &Since) -> Result<()> {
    for routine in lost::<Routine>(tx, id, since, Kind::Routine)? {
        if routine.agent_id == id {
            routines::forget(tx, &routine)?;
        }
    }
    for trigger in lost::<Trigger>(tx, id, since, Kind::Trigger)? {
        if trigger.own.agent_id == id {
            triggers::forget(tx, &trigger)?;
        }
    }
    for mailbox in lost::<Mailbox>(tx, id, since, Kind::Mailbox)? {
        if mailbox.agent_id == id {
            mail::forget(tx, &mailbox)?;
        }
    }
    for access in lost::<Access>(tx, id, since, Kind::Remote)? {
        if access.agent_id == id {
            remote::forget(tx, access.id)?;
        }
    }
    Ok(())
}

/// Those of a mochi that are gone there and still here.
fn lost<T: Row>(db: &Db, id: MochiId, since: &Since, kind: Kind) -> Result<Vec<T>>
where
    T::Id: FromStr,
{
    let of = format!("{id}/");
    let lost = since.of(kind, &of).filter(|one| since.lost(kind, format!("{of}{one}")));
    let here = lost.filter_map(|one| one.parse().ok()).map(|one| db.find::<T>(one));
    Ok(here.collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
}

struct There {
    profile: Profile,
    config: Option<Config>,
    brain: PathBuf,
}

/// Who it is, what it runs on, and where its memory is.
fn who(tx: &mut Tx, mut mochi: Mochi, there: There, since: &Since) -> Result<()> {
    let There { profile, config, brain } = there;
    let id = profile.id;
    let (is_other, is_set) = (since.has(Kind::Profile, id), since.has(Kind::Row, format!("agents:runtime:{id}")));
    let is_elsewhere =
        since.has(Kind::Row, "agents:brain-root") || since.has(Kind::Row, format!("agents:brain-dir:{id}"));
    if is_elsewhere && brain.is_dir() {
        mochi.brain = brain;
    }
    let before = mochi.profile.clone();
    if is_other {
        // Who comes with Boite is told what this version says, whatever that one said.
        let words = profile.builtin.map(builtin::said);
        let revision = before.revision.max(profile.revision) + 1;
        mochi.profile = builtin::beside(tx, Profile { revision, updated_at: tx.now, ..profile })?;
        if let Some((domain, instructions)) = words {
            (mochi.profile.own.domain, mochi.profile.own.instructions) = (domain, instructions);
        }
    }
    if is_set {
        mochi.config = config;
        team::take_over(tx, mochi.thread(), Some(mochi.config().subagents), None)?;
    }
    if !is_other && !is_set && !is_elsewhere {
        return Ok(());
    }
    tx.put(&mochi)?;
    settings::changed(tx, id)?;
    if is_other { follow(tx, &mochi, &before.own) } else { Ok(()) }
}

/// Its conversation has the name that it has, and runs on what it runs on.
fn follow(tx: &mut Tx, mochi: &Mochi, before: &Draft) -> Result<()> {
    let own = &mochi.profile.own;
    let Some(here) = tx.find::<Thread>(mochi.thread())?.filter(|thread| moves::refuse_locked(thread).is_ok()) else {
        return Ok(());
    };
    let mut thread = here.clone();
    if thread.title != own.name {
        (thread.title, thread.title_source) = (own.name.clone(), TitleSource::User);
    }
    if own.selection != before.selection {
        let Selection { account_id, model, effort, permission_mode, .. } = own.selection.clone();
        if let Some(account) = tx.find::<Account>(account_id)?.filter(|account| account.id != thread.account_id) {
            // What an agent of another kind can do of it is not known yet.
            thread.context_mode = thread.context_mode.take().filter(|_| account.provider_id == thread.provider_id);
            threads::hand_over(tx, &mut thread, &account, model.clone())?;
        }
        if thread.account_id == account_id {
            (thread.model, thread.effort, thread.permission_mode) = (model, effort, permission_mode);
            thread.selection_version += 1;
        }
    }
    tx.put(&thread)?;
    if thread.selection_version != here.selection_version {
        agent::outdated(tx, thread.id)?;
    }
    if own.status != Standing::Active {
        pass::halt(tx, Some(mochi.profile.id))?;
    }
    let archived = own.status == Standing::Archived;
    if archived != thread.archived {
        let asked = ArchiveParams { thread_id: thread.id, archived: Some(archived), only_if_idle: false };
        threads::archive(tx, asked)?;
    }
    Ok(())
}
