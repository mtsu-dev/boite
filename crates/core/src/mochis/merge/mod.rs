//! Several mochis made into one, and that undone.
//!
//! The merged one is new: it has its own conversation and its own folder, which [layout] says what is in. It
//! [takes](gather) what the others had going on, and they are put away as they were, so an [undo] has only to give that
//! back.
//!
//! It happens at once or not at all. The folder is named in a document before anything is in it: a core that stopped
//! before the merge was done erases it when it starts.

mod check;
mod gather;
pub mod introduction;
mod layout;
mod names;
mod open;
mod rules;
mod undo;

pub use check::absent;
pub use undo::{names, origins};

use super::{
    Mochi, away, desk,
    folder::{self, ARCHIVE},
    mail, remote, routines, triggers,
};
use crate::{
    App, disk,
    error::{Error, Result, log, refuse},
    mcp, order,
    requests::Request,
    router::{Ctx, Routes},
    store::{Db, Document, Tx, View},
};
use api::{
    MailboxId, MochiId, RemoteId, ThreadId, Time, TriggerId,
    merges::{
        Candidate, Excess, Merge, MergeParams, Merged, Plan, Preview, PreviewParams, Previewed, Undo, WorkFolders,
    },
    mochis::Standing,
    moves::WorkFolder,
    routines::Routine,
};
use check::{blocked, check, excess};
use layout::{Layout, copy_tree, has_check};
use names::Names;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

/// How many are merged at once.
const MOST: usize = 50;
/// What a session lists of them.
const SKILLS: usize = 50;

/// A mochi that is merged, as it is on disk and beside its row.
pub struct Old {
    pub mochi: Mochi,
    /// The notebook it becomes.
    pub slug: String,
    pub rules: String,
    memory: String,
    open: String,
    archive: String,
    routines: Vec<Routine>,
    /// Where it worked, if something is there.
    work: Option<WorkFolder>,
}

/// What a merge did, for as long as it can be undone and for what its mochi recalls.
#[derive(Clone, Serialize, Deserialize)]
struct Record {
    at: Time,
    name: String,
    thread: ThreadId,
    /// The one that has what came after, when it is undone.
    into: MochiId,
    from: Vec<Source>,
    desk: Vec<ThreadId>,
    /// The conversations that were given to one of them.
    entrusted: Vec<(ThreadId, MochiId)>,
    /// Its name before: two may have had the same.
    remotes: Vec<(RemoteId, MochiId, String)>,
    /// Whether each was on.
    triggers: Vec<(TriggerId, MochiId, bool)>,
    mailboxes: Vec<(MailboxId, MochiId)>,
    undone: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Source {
    id: MochiId,
    name: String,
    standing: Standing,
    thread: ThreadId,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Kept(Option<Record>);

impl Document for Kept {
    const NAME: &'static str = "merges";
    type Id = MochiId;
}

/// The folder of one that is being made.
#[derive(Default, Serialize, Deserialize)]
struct Begun(PathBuf);

impl Document for Begun {
    const NAME: &'static str = "merging";
    type Id = MochiId;
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Preview>(preview);
    routes.call::<Merge, _>(merge);
    routes.write::<Undo>(undo::undo);
}

fn preview(view: &View, asked: PreviewParams) -> Result<Previewed> {
    if asked.agent_ids.len() > MOST {
        refuse!("agentIds: expected at most {MOST} mochis");
    }
    let mut candidates = vec![];
    for mochi in super::all(view)?.into_iter().filter(|mochi| mochi.profile.own.status != Standing::Archived) {
        candidates.push(Candidate {
            memory: folder::file(&mochi.brain.join(folder::MEMORY))?.chars().count()
                + super::notebooks::all(&mochi.brain)?.iter().map(|notebook| notebook.characters).sum::<usize>(),
            blocked: blocked(view, &mochi)?,
            agent_id: mochi.profile.id,
            name: mochi.profile.own.name,
            domain: mochi.profile.own.domain,
            avatar: mochi.profile.own.avatar,
            status: mochi.profile.own.status,
        });
    }
    let can = |id: &MochiId| candidates.iter().any(|one| one.agent_id == *id && one.blocked.is_none());
    let mut chosen: Vec<_> = asked.agent_ids.iter().copied().filter(can).collect();
    if chosen.len() < 2 {
        return Ok(Previewed { candidates, plan: None });
    }
    let into = asked.into.filter(|into| chosen.contains(into)).unwrap_or(chosen[0]);
    order::by_key(&mut chosen, |id| *id != into);
    let olds = read(view, view.app, &chosen)?;
    let layout = Layout::of(&olds, MochiId::new(), olds[0].mochi.name(), Time::now())?;
    Ok(Previewed { candidates, plan: Some(plan(view, &olds, &layout)?) })
}

fn read(db: &Db, app: &App, ids: &[MochiId]) -> Result<Vec<Old>> {
    let (mut slugs, mut rest) = (Names::default(), away::COUNTED);
    let old = |id: &MochiId| {
        let mochi = db.get::<Mochi>(*id)?;
        let brain = folder::read(&mochi.brain)?;
        Ok(Old {
            slug: slugs.slug(mochi.name()),
            rules: brain.instructions,
            memory: brain.memory,
            open: folder::file(&mochi.brain.join(super::open::FILE))?,
            archive: folder::file(&mochi.brain.join(ARCHIVE))?,
            routines: routines::of(db, *id)?,
            work: away::worked(app, *id, &mut rest),
            mochi,
        })
    };
    ids.iter().map(old).collect()
}

fn plan(db: &Db, olds: &[Old], layout: &Layout) -> Result<Plan> {
    let ids: Vec<_> = olds.iter().map(|old| old.mochi.profile.id).collect();
    let routines = layout.routines.iter().filter(|routine| !routines::is_spent(&routine.now)).count();
    let checks = layout.routines.iter().filter(|routine| has_check(&routine.now)).count();
    let (mut threads, mut problems) = (HashSet::new(), vec![]);
    let (mut remotes, mut events, mut mailboxes) = (0, 0, 0);
    for id in &ids {
        threads.extend(desk::places(db, *id)?.into_iter().map(|place| place.thread));
        remotes += remote::of(db, *id)?.len();
        events += triggers::of(db, *id)?.len();
        mailboxes += mail::of(db, *id)?.len();
    }
    let rights = gather::rights(olds).unwrap_or_default();
    for (list, lines) in [("alone", rights.alone), ("ask", rights.ask), ("never", rights.never)] {
        if lines.len() > super::profile::RIGHTS {
            problems.push(Excess::Rights { list: list.into(), lines: lines.len(), max: super::profile::RIGHTS });
        }
    }
    let mut check = |count: usize, max: usize, excess: fn(usize, usize) -> Excess| {
        if count > max {
            problems.push(excess(count, max));
        }
    };
    check(layout.notebooks.len(), super::notebooks::MOST, |count, max| Excess::Notebooks { count, max });
    check(layout.skills, SKILLS, |count, max| Excess::Skills { count, max });
    check(routines, routines::MOST, |count, max| Excess::Routines { count, max });
    check(events, triggers::MOST, |count, max| Excess::Triggers { count, max });
    check(mailboxes, mail::MOST, |count, max| Excess::Mailboxes { count, max });
    check(remotes, remote::MOST, |count, max| Excess::Remote { count, max });
    check(layout.long(), rules::LONGEST, |characters, max| Excess::Rules { characters, max });
    let work: Vec<_> = olds.iter().filter_map(|old| old.work.as_ref()).collect();
    let sum = |sum: WorkFolders, work: &&WorkFolder| WorkFolders {
        files: sum.files + work.files,
        bytes: sum.bytes + work.bytes,
        more: sum.more || work.more,
        mochis: sum.mochis + 1,
    };
    Ok(Plan {
        into: ids[0],
        notebooks: layout.notebooks.clone(),
        projects: 0,
        routines,
        triggers: events,
        threads: threads.len(),
        connectors: mcp::linked(db, &ids)?,
        budget_usd: gather::budget(olds),
        rules: layout.rules,
        work_folders: (!work.is_empty()).then(|| work.iter().fold(WorkFolders::default(), sum)),
        checks: Some(checks).filter(|checks| *checks > 0),
        problems,
        agent_ids: ids,
    })
}

async fn merge(ctx: Ctx, asked: MergeParams) -> Result<Merged> {
    let Ctx { app, caller, client } = ctx;
    let work = move || {
        // The folder is said before it is made.
        let id = MochiId::new();
        let first = app.write(|tx| {
            let request = request(&asked)?;
            if let Some(before) = made(tx, &request)? {
                return Ok(Err(before));
            }
            check(tx, &asked)?;
            let path = folder::place(tx, id, asked.name.trim())?;
            Begun(path.clone()).put(tx, id)?;
            Ok(Ok(path))
        })?;
        let path = match first {
            Ok(path) => path,
            Err(before) => return Ok(before),
        };
        app.write_for(caller, Some(client), |tx| make(tx, id, &path, &asked)).inspect_err(|_| {
            discard(app, id).unwrap_or_else(|error| log!("the folder of a merge that failed: {error:?}"));
        })
    };
    host::task::spawn_blocking(work).await?
}

fn request(asked: &MergeParams) -> Result<Option<Request>> {
    let said = json!([asked.agent_ids, asked.into, asked.name.trim()]);
    asked.request_id.as_deref().map(|id| Request::new("merge", id, &said)).transpose()
}

/// What the same request made before.
fn made(db: &Db, request: &Option<Request>) -> Result<Option<Merged>> {
    let Some(id) = request.as_ref().map(|request| request.before(db)).transpose()?.flatten() else { return Ok(None) };
    let Ok(id) = id.parse() else { return Ok(None) };
    Ok(Kept::of(db, id)?.0.map(|record| answer(id, &record)))
}

fn answer(agent_id: MochiId, record: &Record) -> Merged {
    let from = record.from.iter().map(|old| old.name.clone()).collect();
    Merged { agent_id, thread_id: record.thread, name: record.name.clone(), from }
}

fn make(tx: &mut Tx, id: MochiId, path: &Path, asked: &MergeParams) -> Result<Merged> {
    let request = request(asked)?;
    Begun::forget(tx, id)?;
    if let Some(before) = made(tx, &request)? {
        return Ok(before);
    }
    let ids = check(tx, asked)?;
    let (name, olds) = (asked.name.trim(), read(tx, tx.app, &ids)?);
    let layout = Layout::of(&olds, id, name, tx.now)?;
    let plan = plan(tx, &olds, &layout)?;
    if !plan.problems.is_empty() {
        let said = plan.problems.iter().map(excess).collect::<Vec<_>>().join("; ");
        return Err(Error::Because(
            format!("agents.merge: the merged mochi would pass what a mochi holds: {said}; nothing was merged"),
            json!({ "field": "agentIds", "problems": plan.problems }),
        ));
    }
    for folder in ["notebooks", "skills"] {
        fs::create_dir_all(path.join(folder))?;
    }
    for (name, text) in &layout.texts {
        disk::write_whole(&path.join(name), text)?;
    }
    for (from, to) in &layout.copies {
        copy_tree(from, &path.join(to))?;
    }
    let record = gather::gather(tx, id, name, path.to_path_buf(), &olds, layout)?;
    if let Some(request) = &request {
        request.remember(tx, id)?;
    }
    let answer = answer(id, &record);
    Kept(Some(record)).put(tx, id)?;
    Ok(answer)
}

/// Erases what a merge that was never done wrote.
fn discard(app: &'static App, id: MochiId) -> Result<()> {
    app.write(|tx| {
        let Begun(path) = Begun::of(tx, id)?;
        if tx.find::<Mochi>(id)?.is_none() && !path.as_os_str().is_empty() {
            for folder in [path, app.dir.join("agent-workspaces").join(id.to_string())] {
                if folder.exists() {
                    fs::remove_dir_all(folder)?;
                }
            }
        }
        Begun::forget(tx, id)
    })
}

/// A mochi goes to another machine: what it was made of stays here for good.
pub fn forget(tx: &mut Tx, id: MochiId) -> Result<()> {
    Kept::forget(tx, id)
}

/// The core starts: those it was in the middle of never were.
pub fn start(app: &'static App) -> Result<()> {
    app.read(|view| Begun::ids(view))?.into_iter().try_for_each(|id| discard(app, id))
}

/// The conversations of those that one was made of, which it still recalls.
pub fn former(db: &Db, id: MochiId) -> Result<Vec<(ThreadId, String)>> {
    let from = Kept::of(db, id)?.0.map(|record| record.from).unwrap_or_default();
    Ok(from.into_iter().map(|old| (old.thread, format!("{} (before the merge)", old.name))).collect())
}
