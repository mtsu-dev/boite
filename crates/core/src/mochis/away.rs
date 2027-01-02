//! A mochi that leaves for another machine or comes from one: what goes along with its folder, and what becomes of
//! the rest. The way itself is a matter of [`moves`](crate::moves).

use super::{
    Household, Mochi, afar, builtin,
    facts::{self, Fact},
    household, mail, merge, pass, pictures, profile, remote, route_named, routines, tidy, triggers, wakes,
};
use crate::{
    App, asks, contacts,
    error::{Result, refuse},
    moves::{
        Agent,
        parcel::{self, FACTS, Parcel},
    },
    panel_apps,
    store::{Db, Tx},
    team, threads,
    timers::{self, Timer},
};
use api::{
    MochiId, MochiSessionId, ThreadId, Time,
    messages::Text,
    mochis::{Config, Draft, Profile, Selection, Session, Standing},
    moves::{Left, WorkFolder},
    routines::{Builtin, Routine, SaveParams, Schedule},
    threads::{ArchiveParams, Thread},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// How many files and folders one look counts, those of a merge together.
pub const COUNTED: u64 = 20_000;

fn work_folder(app: &App, id: MochiId) -> PathBuf {
    app.dir.join("agent-workspaces").join(id.to_string()).join(format!("agent-{id}"))
}

/// What the parcel of a mochi says of it now.
pub fn profile(app: &App, mochi: &Mochi) -> parcel::Profile {
    let Draft { name, domain, instructions, avatar, selection, status, pinned, notify, watch_minutes, rights } =
        mochi.profile.own.clone();
    let Selection { provider_id, model, effort, permission_mode, .. } = selection;
    parcel::Profile {
        id: mochi.profile.id,
        name,
        domain,
        instructions,
        picture: pictures::data_url(app, &avatar),
        avatar,
        status: if status == Standing::Paused { status } else { Standing::Active },
        builtin: mochi.profile.builtin,
        pinned,
        notify,
        watch_minutes,
        rights,
        project_ids: vec![],
        selection: Agent { provider_id, model, effort, speed: None, permission_mode },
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

/// What it was not told yet. A routine that is due is told by its schedule there, who asked from outside asked here, and
/// a chat goes with its contact.
pub fn facts(db: &Db, id: MochiId) -> Result<Vec<parcel::Fact>> {
    let sql = "SELECT key, text, at FROM facts WHERE mochi = ?1 AND turn IS NULL AND substr(key, 1, 8) <> 'outside:'
        AND substr(key, 1, 8) <> 'routine:' AND substr(key, 1, 7) <> 'trigger'
        AND substr(key, 1, 13) <> 'contact-chat-' ORDER BY at, rowid";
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
        triggers: count("SELECT count(*) FROM triggers WHERE mochi = ?1")?,
        mailboxes: count("SELECT count(*) FROM mailboxes WHERE mochi = ?1")?,
        decisions: asks::questions(db, Some(mochi.thread()))?.iter().filter(|it| it.decision.is_some()).count() as u64,
        connectors: count("SELECT count(*) FROM mcp_servers, json_each(data, '$.agents') WHERE key = ?1")?,
        threads: count("SELECT count(*) FROM desk WHERE mochi = ?1")? + afar::of(db, mochi, Time::now())?.len() as u64,
        remote: Some(count("SELECT count(*) FROM remotes WHERE mochi = ?1")?),
        grants: grants.iter().filter(|grant| grant.agent_ids.iter().flatten().any(|own| *own == id)).count() as u64,
        work_folder: worked(app, id, &mut COUNTED.clone()),
        merged: merge::names(db, id)?,
        checks: Some(checks.collect()),
        apps: Some(panel_apps::names(db, mochi.thread())?.len() as u64),
        ..Left::default()
    })
}

/// Where a mochi works, if something is there. `rest` is how many files and folders the look may still count.
pub fn worked(app: &App, id: MochiId, rest: &mut u64) -> Option<WorkFolder> {
    counted(&work_folder(app, id), rest)
}

/// What a folder holds, if it holds something. A link is a file of no size, and leads nowhere.
fn counted(folder: &Path, rest: &mut u64) -> Option<WorkFolder> {
    let mut found = WorkFolder { path: folder.to_string_lossy().into_owned(), files: 0, bytes: 0, more: false };
    let mut open = vec![folder.to_path_buf()];
    fs::symlink_metadata(folder).ok().filter(fs::Metadata::is_dir)?;
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if *rest == 0 {
                return Some(WorkFolder { more: true, ..found });
            }
            *rest -= 1;
            let about = entry.metadata().ok();
            if about.as_ref().is_some_and(fs::Metadata::is_dir) {
                open.push(entry.path());
            } else {
                let bytes = about.filter(fs::Metadata::is_file).map_or(0, |about| about.len());
                (found.files, found.bytes) = (found.files + 1, found.bytes + bytes);
            }
        }
    }
    Some(found).filter(|found| found.files > 0)
}

/// The conversations of its desk, by title.
pub fn titles(db: &Db, id: MochiId) -> Result<Vec<String>> {
    let sql = "SELECT threads.data ->> 'title' FROM desk JOIN threads ON id = desk.thread WHERE mochi = ?1 LIMIT 3";
    let mut titles = db.all(sql, [id], |row| row.get(0))?;
    let there = db.find::<Mochi>(id)?.map(|mochi| afar::of(db, &mochi, Time::now())).transpose()?;
    titles.extend(there.into_iter().flatten().map(|(_, place)| place.row.title));
    titles.truncate(3);
    Ok(titles)
}

/// It lives on another machine now, which its conversation says if `machine` names it. That one stays here to be read, and
/// its folder under another name.
pub fn leave(tx: &mut Tx, id: MochiId, machine: Option<&str>) -> Result<()> {
    let mochi = tx.get::<Mochi>(id)?;
    let thread_id = mochi.thread();
    pass::halt(tx, Some(id))?;
    if let Some(machine) = machine {
        wakes::remark(tx, thread_id, Text { text: format!("Moved to {machine}"), ..Text::default() })?;
    }
    forget_wakers(tx, id)?;
    contacts::operator_leaves(tx, id)?;
    asks::close_all(tx, thread_id)?;
    tx.execute("DELETE FROM facts WHERE mochi = ?1", [id])?;
    tx.execute("DELETE FROM desk WHERE mochi = ?1", [id])?;
    tx.execute("DELETE FROM desk_there WHERE mochi = ?1", [id])?;
    timers::unset(tx, &Timer::Facts(id))?;
    for kept in [
        "alone", "heard", "held", "later", "session", "spent", "spotted", "told", "unread", "unseen", "waited", "woken",
    ] {
        tx.execute("DELETE FROM documents WHERE id = ?1", [format!("{kept}/{thread_id}")])?;
    }
    for kept in ["remembered", "nights"] {
        tx.execute("DELETE FROM documents WHERE id = ?1", [format!("{kept}/{id}")])?;
    }
    merge::forget(tx, id)?;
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

/// Nothing that its person set up wakes it any more.
pub fn forget_wakers(tx: &mut Tx, id: MochiId) -> Result<()> {
    for routine in routines::of(tx, id)? {
        routines::forget(tx, &routine)?;
    }
    for access in remote::of(tx, id)? {
        remote::forget(tx, access.id)?;
    }
    for trigger in triggers::of(tx, id)? {
        triggers::forget(tx, &trigger)?;
    }
    mail::forget_all(tx, id)
}

/// Gives a folder a name that says why nobody lives in it. One that holds nothing goes.
fn aside(folder: &Path, why: &str) -> std::io::Result<()> {
    if !folder.exists() || fs::remove_dir(folder).is_ok() {
        return Ok(());
    }
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(format!("-{why}-{}", Time::now().0));
    fs::rename(folder, folder.with_file_name(name))
}

/// Puts a folder that is ready in the place of a mochi.
pub fn settle(from: &Path, to: &Path) -> Result<()> {
    aside(to, "before-move")?;
    Ok(fs::rename(from, to)?)
}

/// Whose folder goes to `folder` is asked first, so that it is made beside it.
pub fn place(tx: &Tx, asked: &parcel::Profile) -> Result<PathBuf> {
    if let Some(kind) = asked.builtin {
        builtin::refuse_second(tx, kind)?;
    }
    if let Some(mochi) = tx.find::<Mochi>(asked.id)? {
        refuse!("this machine already holds {}; it came by another move or was never removed here", mochi.name());
    }
    super::folder::place(tx, asked.id, &asked.name)
}

fn draft(app: &App, asked: &parcel::Profile, selection: Selection) -> Draft {
    let words = asked.builtin.map(builtin::said);
    let (domain, instructions) = words.unwrap_or_else(|| (asked.domain.clone(), asked.instructions.clone()));
    // The robot its numbers draw, when its picture did not come.
    let has_face = !asked.avatar.starts_with("img:") || pictures::has(app, &asked.avatar);
    Draft {
        name: asked.name.clone(),
        domain,
        instructions,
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
    let mut own = profile::checked(tx, draft(tx.app, &parcel.profile, selection), None)?;
    if own.status != Standing::Archived {
        own.name = profile::free_name(tx, &own.name, Some(id))?;
    }
    let session = Session {
        id: MochiSessionId::new(),
        revision: 1,
        created_at: now,
        updated_at: now,
        agent_id: id,
        thread_id: ThreadId::new(),
    };
    let config = config(parcel.settings.as_ref(), &own.selection);
    let profile = Profile { id, revision: 1, created_at: now, updated_at: now, builtin: parcel.profile.builtin, own };
    let mut mochi = Mochi { profile, session, config, brain };
    profile::begin(tx, &mut mochi)?;
    if let Some(config) = &mochi.config {
        team::configure(tx, mochi.thread(), config.subagents.clone())?;
    }
    arrange(tx, id, &parcel.routines)?;
    hear(tx, id, &parcel.facts)?;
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
fn hear<'a>(tx: &mut Tx, id: MochiId, facts: impl IntoIterator<Item = &'a parcel::Fact>) -> Result<()> {
    for parcel::Fact { key, text, .. } in facts.into_iter().cloned() {
        facts::tell(tx, id, Fact { key, text, waits: true, ..Fact::default() })?;
    }
    Ok(())
}

/// The machine it came from sent more, for it was changed there on the way. What did not change there stays as it is.
pub fn catch_up(tx: &mut Tx, now: &Parcel, before: Option<&Parcel>) -> Result<()> {
    let id = now.profile.id;
    let is_same = |same: fn(&Parcel, &Parcel) -> bool| before.is_some_and(|before| same(before, now));
    if !is_same(|before, now| before.profile == now.profile && before.settings == now.settings) {
        let mochi = tx.get::<Mochi>(id)?;
        let route = mochi.profile.own.selection.clone();
        let mut own = profile::checked(tx, draft(tx.app, &now.profile, route.clone()), Some(&mochi))?;
        // It may have arrived under another name than it has there.
        if before.is_some_and(|before| before.profile.name == now.profile.name) {
            own.name.clone_from(&mochi.profile.own.name);
        } else if own.status != Standing::Archived {
            own.name = profile::free_name(tx, &own.name, Some(id))?;
        }
        profile::rewrite(tx, mochi, own, config(now.settings.as_ref(), &route))?;
    }
    if !is_same(|before, now| before.routines == now.routines) {
        arrange(tx, id, &now.routines)?;
    }
    hear(tx, id, now.facts.iter().filter(|fact| before.is_none_or(|before| !before.facts.contains(fact))))
}

/// Whether all that a parcel says of a mochi, but for its folder, is still so.
pub fn is_same(tx: &Tx, parcel: &Parcel) -> Result<bool> {
    let id = parcel.profile.id;
    let mochi = tx.get::<Mochi>(id)?;
    let now = parcel::Profile { picture: parcel.profile.picture.clone(), ..profile(tx.app, &mochi) };
    let is_told = routines(tx, id)? == parcel.routines && facts(tx, id)? == parcel.facts;
    Ok(is_told && now == parcel.profile && settings(&mochi) == parcel.settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(folder: &Path, mut rest: u64) -> Option<(u64, u64, bool)> {
        counted(folder, &mut rest).map(|found| (found.files, found.bytes, found.more))
    }

    #[test]
    fn a_work_folder_is_counted_as_far_as_one_look_goes() {
        let root = std::env::temp_dir().join(format!("boite-{}", MochiId::new()));
        let full = root.join("full");
        fs::create_dir_all(full.join("deep")).unwrap();
        fs::create_dir_all(root.join("hollow/deep")).unwrap();
        for (index, name) in ["a", "b", "deep/c", "deep/d"].iter().enumerate() {
            fs::write(full.join(name), "x".repeat(index * 100)).unwrap();
        }
        assert_eq!((count(&root.join("none"), 9), count(&root.join("hollow"), 9)), (None, None));
        // Four files and their folder are five.
        assert_eq!(count(&full, 5), Some((4, 600, false)));
        assert!(count(&full, 4).is_some_and(|(files, _, more)| files < 4 && more));
        let mut rest = 7;
        assert!(!counted(&full, &mut rest).unwrap().more);
        assert!(counted(&full, &mut rest).unwrap().more, "one look has one bound");

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            // A link is one file of no size, wherever it leads, and no work folder.
            symlink(root.join("hollow"), full.join("link")).unwrap();
            assert_eq!(count(&full, 9), Some((5, 600, false)));
            symlink(&full, root.join("linked")).unwrap();
            assert_eq!(count(&root.join("linked"), 9), None);
            // One that cannot be read holds nothing, and the rest counts.
            fs::remove_file(full.join("link")).unwrap();
            fs::create_dir(full.join("shut")).unwrap();
            fs::set_permissions(full.join("shut"), fs::Permissions::from_mode(0o0)).unwrap();
            assert_eq!(count(&full, 9), Some((4, 600, false)));
            fs::set_permissions(full.join("shut"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }
}
