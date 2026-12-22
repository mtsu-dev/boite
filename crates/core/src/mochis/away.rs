//! A mochi that leaves for another machine or comes from one: what goes along with its folder, and what becomes of
//! the rest. The way itself is a matter of [`moves`](crate::moves).

use super::{
    Household, Mochi,
    facts::{self, Fact},
    household, pass, pictures, profile, remote, route_named, routines, tidy, wakes,
};
use crate::{
    App,
    error::{Result, refuse},
    moves::parcel::{self, FACTS, Parcel},
    store::{Db, Tx},
    team, threads,
    timers::{self, Timer},
};
use api::{
    MochiId, MochiSessionId, ThreadId,
    messages::Text,
    mochis::{Config, Draft, Profile, Selection, Session, Standing},
    moves::{Left, Notice, WorkFolder},
    routines::{Builtin, Routine, SaveParams, Schedule},
    threads::{ArchiveParams, Thread},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// How many files and folders one look counts.
const COUNTED: u64 = 20_000;

fn work_folder(app: &App, id: MochiId) -> PathBuf {
    app.dir.join("agent-workspaces").join(id.to_string()).join(format!("agent-{id}"))
}

/// What the parcel of a mochi says of it now.
pub fn profile(app: &App, own: &Draft, id: MochiId) -> parcel::Profile {
    let Draft { name, domain, instructions, avatar, selection, status, pinned, notify, watch_minutes, rights } =
        own.clone();
    let Selection { provider_id, model, effort, permission_mode, .. } = selection;
    parcel::Profile {
        id,
        name,
        domain,
        instructions,
        picture: pictures::data_url(app, &avatar),
        avatar,
        status: if status == Standing::Paused { status } else { Standing::Active },
        builtin: None,
        pinned,
        notify,
        watch_minutes,
        rights,
        project_ids: vec![],
        selection: parcel::Selection { provider_id, model, effort, permission_mode },
    }
}

pub fn settings(mochi: &Mochi) -> Option<parcel::Settings> {
    let config = mochi.config.as_ref()?;
    Some(parcel::Settings {
        auto_memory: config.auto_memory != Some(false),
        nightly_tidy: config.nightly_tidy != Some(false),
        event_wakes: false,
        add_projects: config.add_projects == Some(true),
        daily_budget_usd: config.daily_budget_usd,
        subagents: parcel::Subagents {
            enabled: config.subagents.enabled,
            paused: config.subagents.paused,
            any_model: config.subagents.any_model != Some(false),
        },
    })
}

pub fn routines(db: &Db, id: MochiId) -> Result<Vec<parcel::Routine>> {
    let all = routines::of(db, id)?.into_iter().map(|routine| parcel::Routine {
        spent: matches!(routine.schedule, Schedule::Once { .. }) && routine.last_scheduled_at.is_some(),
        name: routine.name,
        prompt: routine.prompt,
        schedule: routine.schedule,
        enabled: routine.enabled,
        check: routine.check,
        builtin: routine.builtin,
    });
    Ok(all.collect())
}

/// What it was not told yet. A routine that is due is told by its schedule there, and who asked from outside asked here.
pub fn facts(db: &Db, id: MochiId) -> Result<Vec<parcel::Fact>> {
    let sql = "SELECT key, text, at FROM facts WHERE mochi = ?1 AND turn IS NULL AND substr(key, 1, 7) <> 'remote:'
        AND substr(key, 1, 8) <> 'routine:' ORDER BY at, rowid";
    let all =
        db.all(sql, [id], |row| Ok(parcel::Fact { key: row.get(0)?, text: row.get(1)?, written: row.get(2)? }))?;
    if all.len() > FACTS {
        refuse!("{} facts wait for the mochi, more than the {FACTS} a move carries; let it run once first", all.len());
    }
    Ok(all)
}

pub fn left(db: &Db, app: &App, mochi: &Mochi) -> Result<Left> {
    let id = mochi.profile.id;
    let count = |sql: &str| -> Result<u64> { Ok(db.one::<i64>(sql, [id])?.unwrap_or_default() as u64) };
    let Household { grants, .. } = household(db)?;
    let checks = routines::of(db, id)?.into_iter().filter(|routine| routine.check.is_some()).map(|it| it.name);
    Ok(Left {
        threads: count("SELECT count(*) FROM desk WHERE mochi = ?1")?,
        remote: Some(count("SELECT count(*) FROM remotes WHERE mochi = ?1")?),
        grants: grants.iter().filter(|grant| grant.agent_ids.iter().flatten().any(|own| *own == id)).count() as u64,
        work_folder: counted(&work_folder(app, id)),
        checks: Some(checks.collect()),
        ..Left::default()
    })
}

/// What a folder holds, if it holds something.
fn counted(folder: &Path) -> Option<WorkFolder> {
    let mut found = WorkFolder { path: folder.to_string_lossy().into_owned(), files: 0, bytes: 0, more: false };
    let (mut open, mut seen) = (vec![folder.to_path_buf()], 0);
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).ok()?.flatten() {
            seen += 1;
            if seen > COUNTED {
                return Some(WorkFolder { more: true, ..found });
            }
            let Ok(about) = entry.metadata() else { continue };
            if about.is_dir() {
                open.push(entry.path());
            } else {
                (found.files, found.bytes) = (found.files + 1, found.bytes + about.len());
            }
        }
    }
    Some(found).filter(|found| found.files > 0)
}

/// The conversations of its desk, by title.
pub fn titles(db: &Db, id: MochiId) -> Result<Vec<String>> {
    let sql = "SELECT threads.data ->> 'title' FROM desk JOIN threads ON id = desk.thread WHERE mochi = ?1 LIMIT 3";
    db.all(sql, [id], |row| row.get(0))
}

/// It lives on another machine now. Its conversation stays here to be read, and its folder under another name.
pub fn leave(tx: &mut Tx, id: MochiId, machine: &str) -> Result<()> {
    let mochi = tx.get::<Mochi>(id)?;
    let thread_id = mochi.thread();
    pass::halt(tx, Some(id))?;
    wakes::remark(tx, thread_id, Text { text: format!("Moved to {machine}"), ..Text::default() })?;
    for routine in routines::of(tx, id)? {
        routines::forget(tx, &routine)?;
    }
    for access in remote::of(tx, id)? {
        remote::forget(tx, access.id)?;
    }
    tx.execute("DELETE FROM facts WHERE mochi = ?1", [id])?;
    tx.execute("DELETE FROM desk WHERE mochi = ?1", [id])?;
    timers::unset(tx, &Timer::Facts(id))?;
    for kept in ["alone", "heard", "session", "spent", "told", "unread", "woken"] {
        tx.execute("DELETE FROM documents WHERE id = ?1", [format!("{kept}/{thread_id}")])?;
    }
    for kept in ["remembered", "nights"] {
        tx.execute("DELETE FROM documents WHERE id = ?1", [format!("{kept}/{id}")])?;
    }
    tx.remove::<Mochi>(id)?;
    tx.mochis_changed();
    if !tx.get::<Thread>(thread_id)?.archived {
        threads::archive(tx, ArchiveParams { thread_id, archived: Some(true), only_if_idle: false })?;
    }
    tx.then(move |_| {
        if let Err(error) = aside(&mochi.brain, "moved") {
            crate::error::log!("{}: {error}", mochi.brain.display());
        }
    });
    Ok(())
}

/// Gives a folder a name that says why nobody lives in it. One that holds nothing goes.
fn aside(folder: &Path, why: &str) -> std::io::Result<()> {
    if !folder.exists() || fs::remove_dir(folder).is_ok() {
        return Ok(());
    }
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(format!("-{why}-{}", api::Time::now().0));
    fs::rename(folder, folder.with_file_name(name))
}

/// Puts a folder that is ready in the place of a mochi.
pub fn settle(from: &Path, to: &Path) -> Result<()> {
    aside(to, "before-move")?;
    Ok(fs::rename(from, to)?)
}

/// Whose folder goes to `folder` is asked first, so that it is made beside it.
pub fn place(tx: &Tx, asked: &parcel::Profile) -> Result<PathBuf> {
    if let Some(mochi) = tx.find::<Mochi>(asked.id)? {
        refuse!("this machine already holds {}; it came by another move or was never removed here", mochi.name());
    }
    super::folder::place(tx, asked.id, &asked.name)
}

fn draft(app: &App, asked: &parcel::Profile, selection: Selection) -> Draft {
    // The robot its numbers draw, when its picture did not come.
    let has_face = !asked.avatar.starts_with("img:") || pictures::has(app, &asked.avatar);
    Draft {
        name: asked.name.clone(),
        domain: asked.domain.clone(),
        instructions: asked.instructions.clone(),
        avatar: if has_face { asked.avatar.clone() } else { String::new() },
        selection,
        status: asked.status,
        pinned: asked.pinned,
        notify: asked.notify,
        watch_minutes: asked.watch_minutes,
        rights: asked.rights.clone(),
    }
}

fn config(settings: Option<&parcel::Settings>, route: &Selection) -> Option<Config> {
    let settings = settings?;
    let parcel::Subagents { enabled, paused, any_model } = settings.subagents;
    Some(Config {
        default_route: route.clone(),
        allowed_routes: vec![route_named("default", "Default", route)],
        subagents: api::team::Config { enabled, paused, any_model: Some(any_model), ..Default::default() },
        auto_memory: Some(settings.auto_memory),
        nightly_tidy: Some(settings.nightly_tidy),
        add_projects: Some(settings.add_projects),
        daily_budget_usd: settings.daily_budget_usd.filter(|budget| (0.1..=1_000.0).contains(budget)),
    })
}

/// It lives here from now on, in a conversation of its own that has yet to be told what was said before.
pub fn arrive(tx: &mut Tx, parcel: &Parcel, selection: Selection, brain: PathBuf) -> Result<Thread> {
    let (id, now) = (parcel.profile.id, tx.now);
    let own = profile::checked(tx, draft(tx.app, &parcel.profile, selection), None)?;
    let session = Session {
        id: MochiSessionId::new(),
        revision: 1,
        created_at: now,
        updated_at: now,
        agent_id: id,
        thread_id: ThreadId::new(),
    };
    let config = config(parcel.settings.as_ref(), &own.selection);
    let mut mochi =
        Mochi { profile: Profile { id, revision: 1, created_at: now, updated_at: now, own }, session, config, brain };
    profile::begin(tx, &mut mochi)?;
    if let Some(config) = &mochi.config {
        team::configure(tx, mochi.thread(), config.subagents.clone())?;
    }
    arrange(tx, id, &parcel.routines)?;
    hear(tx, id, &parcel.facts, |_| true)?;
    tidy::arm(tx)?;
    tx.get(mochi.thread())
}

/// Its routines, each from its next time on. A command may print something else here, so nothing is known of it.
fn arrange(tx: &mut Tx, id: MochiId, all: &[parcel::Routine]) -> Result<()> {
    for routine in routines::of(tx, id)? {
        routines::forget(tx, &routine)?;
    }
    for asked in all {
        let value = json!({
            "agentId": id, "name": asked.name, "prompt": asked.prompt, "schedule": asked.schedule,
            "enabled": asked.enabled && !asked.spent, "check": asked.check, "builtin": asked.builtin,
            "apart": (asked.builtin == Some(Builtin::Morning)).then_some(true),
        });
        let Value::Object(value) = value else { continue };
        let made = routines::save(tx, SaveParams { id: None, expected_revision: None, thread_id: None, value })?;
        if let Schedule::Once { at } = asked.schedule
            && asked.spent
        {
            tx.edit(made.id, |routine: &mut Routine| routine.last_scheduled_at = Some(at))?;
        }
    }
    Ok(())
}

/// What waited for it is told in its next turn, and begins none.
fn hear(tx: &mut Tx, id: MochiId, facts: &[parcel::Fact], is_new: impl Fn(&parcel::Fact) -> bool) -> Result<()> {
    for fact in facts.iter().filter(|fact| is_new(fact)) {
        let parcel::Fact { key, text, .. } = fact.clone();
        facts::tell(tx, id, Fact { key, text, waits: true, ..Fact::default() })?;
    }
    Ok(())
}

/// The machine it came from sent more, for it was changed there on the way. What did not change there stays as it is.
pub fn catch_up(tx: &mut Tx, parcel: &Parcel, before: &parcel::Prints) -> Result<parcel::Prints> {
    let (id, now) = (parcel.profile.id, parcel.prints()?);
    let mochi = tx.get::<Mochi>(id)?;
    if (&now.profile, &now.settings) != (&before.profile, &before.settings) {
        let route = mochi.profile.own.selection.clone();
        let own = profile::checked(tx, draft(tx.app, &parcel.profile, route.clone()), Some(&mochi))?;
        profile::rewrite(tx, mochi, own, config(parcel.settings.as_ref(), &route))?;
    }
    if now.routines != before.routines {
        arrange(tx, id, &parcel.routines)?;
    }
    hear(tx, id, &parcel.facts, |fact| before.facts.get(&fact.key).is_none_or(|known| *known < fact.written))?;
    Ok(now)
}

/// Whether all that a parcel says of a mochi, but for its folder, is still so.
pub fn is_same(tx: &Tx, parcel: &Parcel) -> Result<bool> {
    let mochi = tx.get::<Mochi>(parcel.profile.id)?;
    let id = mochi.profile.id;
    let picture = parcel.profile.picture.clone();
    let now = Parcel {
        profile: parcel::Profile { picture, ..profile(tx.app, &mochi.profile.own, id) },
        settings: settings(&mochi),
        routines: routines(tx, id)?,
        facts: facts(tx, id)?,
        ..parcel.clone()
    };
    Ok(now.prints()? == parcel.prints()?)
}

/// What the agent is told of the way it came, and of what did not.
pub fn notice(parcel: &Parcel, from: api::moves::End, to: api::moves::End, brain: api::moves::Contents) -> Notice {
    let at = api::Time::now();
    let note = super::moved::note(parcel, &from.name, &to.name, at, brain);
    Notice { from, to, note, at, by: None }
}
