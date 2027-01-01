//! What a merged mochi takes from those it is made of, in one write.

use super::{Old, Record, Source, layout::Layout};
use crate::{
    error::Result,
    mcp,
    mochis::{
        Household, Mochi, afar, alone, decisions,
        desk::{self, Place},
        facts::{self, Asked},
        household, mail, pictures,
        profile::{self, BUDGET},
        put_household, remote, routines, tidy, triggers,
        words::{line, short, start},
    },
    panel_apps,
    store::{Db, Tx},
    team,
};
use api::{
    MochiId, MochiSessionId, RemoteId, ThreadId, Time,
    mochis::{Config, Draft, Grant, Profile, Rights, Selection, Session, Standing},
    remote::Access,
    threads::PermissionMode,
};
use std::{collections::HashSet, path::PathBuf};

const MERGED: &str = "You were just made by merging other mochis, now archived. Your MEMORY.md is a short map: read it, then the notebook of each domain it lists. Introduce yourself to the user in two sentences: who you are now and which domains you follow. Then list your routines (`boite mochi routines`): those of the old mochis carry their names. Propose, one line each, which could be combined or removed, and change none until the user says which.";
const SPLIT: &str = " Their brain rules were too long together for your AGENTS.md, so each one's are whole in the notebook of its domain, section \"Brain rules\", and AGENTS.md lists where. Read them, then propose to the user a few short rules common to all your domains that AGENTS.md could hold; write nothing until the user says which.";
const APPS: &str = " They kept apps in their panels, which stay with their archived conversations. Ask the user which to make again here (`boite app help`): ";
/// The characters of the name of a remote access.
const NAME: usize = 40;

/// What it may do: never what one of them never did, and alone only what all of them did alone.
pub fn rights(olds: &[Old]) -> Option<Rights> {
    let all: Vec<_> = olds.iter().filter_map(|old| old.mochi.profile.own.rights.as_ref()).collect();
    let has = |list: &[String], right: &str| {
        list.iter().any(|other| line(other).to_lowercase() == line(right).to_lowercase())
    };
    let add = |list: &mut Vec<String>, right: &String| {
        if !has(list, right) {
            list.push(right.clone());
        }
    };
    let mut merged = Rights::default();
    all.iter().flat_map(|rights| &rights.never).for_each(|right| add(&mut merged.never, right));
    for right in all.iter().flat_map(|rights| &rights.ask).filter(|right| !has(&merged.never, right)) {
        add(&mut merged.ask, right);
    }
    for right in all.iter().flat_map(|rights| &rights.alone) {
        if !has(&merged.never, right) && !has(&merged.ask, right) {
            let is_all = all.iter().all(|rights| has(&rights.alone, right));
            add(if is_all { &mut merged.alone } else { &mut merged.ask }, right);
        }
    }
    (!all.is_empty()).then_some(merged)
}

/// What all of them could spend together, unless one could spend anything.
pub fn budget(olds: &[Old]) -> Option<f64> {
    let sum = olds.iter().map(|old| old.mochi.config().daily_budget_usd).sum::<Option<f64>>()?;
    Some(((sum * 100.0).round() / 100.0).min(BUDGET))
}

fn strictness(mode: PermissionMode) -> u8 {
    match mode {
        PermissionMode::Plan => 0,
        PermissionMode::DontAsk => 1,
        PermissionMode::Default => 2,
        PermissionMode::AcceptEdits => 3,
        PermissionMode::BypassPermissions => 4,
        PermissionMode::Yolo => 5,
    }
}

/// It has the face and the model of the first, and holds to the strictest of all.
fn draft(name: &str, olds: &[Old], introduction: &str) -> Draft {
    let own = |old: &Old| old.mochi.profile.own.clone();
    let (first, names) = (own(&olds[0]), olds.iter().map(|old| old.mochi.name()).collect::<Vec<_>>());
    let modes = olds.iter().map(|old| old.mochi.profile.own.selection.permission_mode);
    let permission_mode = modes.min_by_key(|mode| strictness(*mode)).unwrap_or(first.selection.permission_mode);
    let is_paused = olds.iter().all(|old| old.mochi.profile.own.status == Standing::Paused);
    Draft {
        name: name.into(),
        domain: short(&names.join(", "), 500),
        instructions: introduction.into(),
        avatar: pictures::face(&olds[0].mochi),
        selection: Selection { permission_mode, ..first.selection.clone() },
        status: if is_paused { Standing::Paused } else { Standing::Active },
        rights: rights(olds),
        ..first
    }
}

/// A switch that lets it do more stays on only if all of them had it on.
fn config(olds: &[Old], default_route: Selection) -> Config {
    let configs: Vec<_> = olds.iter().map(|old| old.mochi.config()).collect();
    let first = configs[0].clone();
    let paused = configs.iter().map(|config| &config.subagents).find(|team| team.paused);
    let subagents = api::team::Config {
        enabled: configs.iter().all(|config| config.subagents.enabled),
        any_model: Some(configs.iter().all(|config| config.subagents.any_model != Some(false))),
        profiles: first.subagents.profiles.clone(),
        ..paused.unwrap_or(&first.subagents).clone()
    };
    Config {
        default_route,
        subagents,
        add_projects: Some(configs.iter().all(|config| config.add_projects == Some(true))),
        daily_budget_usd: budget(olds),
        ..first
    }
}

pub fn gather(tx: &mut Tx, id: MochiId, name: &str, brain: PathBuf, olds: &[Old], layout: Layout) -> Result<Record> {
    let (now, own) = (tx.now, draft(name, olds, &layout.introduction));
    let ids: Vec<_> = olds.iter().map(|old| old.mochi.profile.id).collect();
    let config = config(olds, own.selection.clone());
    let mut mochi = Mochi {
        session: Session {
            id: MochiSessionId::new(),
            revision: 1,
            created_at: now,
            updated_at: now,
            agent_id: id,
            thread_id: ThreadId::new(),
        },
        config: Some(config.clone()),
        profile: Profile { id, revision: 1, created_at: now, updated_at: now, builtin: None, own },
        brain,
    };
    profile::begin(tx, &mut mochi)?;
    team::configure(tx, mochi.thread(), config.subagents)?;
    grant(tx, &mochi, &ids)?;
    mcp::gather(tx, id, &ids)?;
    for old in olds {
        decisions::gather(tx, mochi.thread(), old.mochi.thread())?;
        alone::gather(tx, mochi.thread(), old.mochi.thread())?;
    }
    for routine in layout.routines {
        tx.put(&routine.now)?;
        routines::arm(tx, &routine.now)?;
    }
    let mut record = Record {
        at: now,
        name: name.into(),
        thread: mochi.thread(),
        into: ids[0],
        from: olds.iter().map(|old| source(&old.mochi)).collect(),
        desk: vec![],
        entrusted: vec![],
        remotes: remotes(tx, id, olds)?,
        triggers: vec![],
        mailboxes: vec![],
        undone: false,
    };
    for old in olds {
        let (owner, is_on) = (old.mochi.profile.id, old.mochi.profile.own.status == Standing::Active);
        for mailbox in mail::of(tx, owner)? {
            record.mailboxes.push((mailbox.id, owner));
            mail::give(tx, mailbox, id)?;
        }
        for trigger in triggers::of(tx, owner)? {
            let enabled = trigger.own.enabled;
            record.triggers.push((trigger.id, owner, enabled));
            triggers::give(tx, trigger, id, enabled && is_on)?;
        }
    }
    for old in &ids {
        let given = desk::places(tx, *old)?.into_iter().filter(|place| place.objective.is_some());
        record.entrusted.extend(given.map(|place| (place.thread, *old)));
        afar::gather(tx, id, *old)?;
    }
    for place in places(tx, &ids)? {
        record.desk.push(place.thread);
        desk::put(tx, id, &place)?;
    }
    move_facts(tx, id, &ids)?;
    for old in olds {
        let own = Draft { status: Standing::Archived, ..old.mochi.profile.own.clone() };
        profile::rewrite(tx, old.mochi.clone(), own, old.mochi.config.clone())?;
    }
    tidy::arm(tx)?;
    let mut text = format!("{MERGED}{}", if layout.rules.split { SPLIT } else { "" });
    let mut apps = vec![];
    for old in olds {
        let theirs = panel_apps::names(tx, old.mochi.thread())?;
        apps.extend(theirs.into_iter().map(|app| format!("{app} ({})", old.mochi.name())));
    }
    if !apps.is_empty() {
        text += &format!("{APPS}{}.", apps.join(", "));
    }
    facts::ask(tx, id, Asked::Merged, text)?;
    Ok(record)
}

fn source(mochi: &Mochi) -> Source {
    let own = &mochi.profile.own;
    Source { id: mochi.profile.id, name: own.name.clone(), standing: own.status, thread: mochi.thread() }
}

/// It has the accounts that all of them had, and the one it runs on where the first had it.
fn grant(tx: &mut Tx, mochi: &Mochi, olds: &[MochiId]) -> Result<()> {
    let mut household: Household = household(tx)?;
    let on = mochi.profile.own.selection.account_id;
    for Grant { account_id, agent_ids } in &mut household.grants {
        let Some(ids) = agent_ids else { continue };
        if olds.iter().all(|old| ids.contains(old)) || *account_id == on && ids.contains(&olds[0]) {
            ids.push(mochi.profile.id);
        }
    }
    put_household(tx, &household)
}

/// The desks of several as one.
pub fn places(db: &Db, ids: &[MochiId]) -> Result<Vec<Place>> {
    let mut all: Vec<Place> = vec![];
    for place in ids.iter().map(|id| desk::places(db, *id)).collect::<Result<Vec<_>>>()?.concat() {
        match all.iter_mut().find(|other| other.thread == place.thread) {
            Some(other) => *other = other.clone().with(&place),
            None => all.push(place),
        }
    }
    Ok(all)
}

/// Their outside agents reach the merged one, each by the same address and under a name of its own. Gives how each was
/// called.
fn remotes(tx: &mut Tx, id: MochiId, olds: &[Old]) -> Result<Vec<(RemoteId, MochiId, String)>> {
    let (mut taken, mut before) = (HashSet::<String>::new(), vec![]);
    for old in olds {
        let owner = old.mochi.profile.id;
        for access in remote::of(tx, owner)? {
            before.push((access.id, owner, access.name.clone()));
            let ended = |end: String| start(&access.name, NAME.saturating_sub(end.chars().count()).max(1)) + &end;
            let mut names = [access.name.clone(), start(&ended(format!(" ({})", old.mochi.name())), NAME)]
                .into_iter()
                .chain((2..).map(|nth: u32| ended(format!(" {nth}"))));
            let name = names.find(|name| !taken.contains(&name.to_lowercase())).unwrap_or_default();
            taken.insert(name.to_lowercase());
            give(tx, access, id, name)?;
        }
    }
    Ok(before)
}

/// Another mochi has the access now.
pub fn give(tx: &mut Tx, access: Access, agent_id: MochiId, name: String) -> Result<()> {
    let revision = access.revision + 1;
    tx.put(&Access { agent_id, name, revision, config_revision: Some(revision), updated_at: tx.now, ..access })
}

/// What they had to hear is for the merged one. Of two about the same, one that wakes it goes before one that waits,
/// and the last before the others. A routine is told of by itself.
fn move_facts(tx: &mut Tx, id: MochiId, olds: &[MochiId]) -> Result<()> {
    let sql = "SELECT rowid, wakes, at FROM facts WHERE mochi = ?1 AND turn IS NULL AND key NOT GLOB 'routine:*' AND key NOT GLOB 'asked:*'";
    let mut rows: Vec<(bool, Time, i64)> = vec![];
    for old in olds {
        rows.extend(tx.all(sql, [old], |row| Ok((row.get(1)?, row.get(2)?, row.get(0)?)))?);
    }
    rows.sort();
    rows.into_iter().try_for_each(|(.., row)| {
        tx.execute("UPDATE OR REPLACE facts SET mochi = ?1 WHERE rowid = ?2", (id, row)).map(drop)
    })
}
