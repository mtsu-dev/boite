//! A mochi that leaves this machine. It goes the way of a conversation, from the same row and by the same steps: its
//! files are sent first, then the question that makes it live there carries all the rest.
//!
//! That question may be asked for long, and nothing of it may be older than the mochi: an answer counts only if what
//! was sent is still what is here, down to the print of the folder. Otherwise it is asked again with what is new.

use super::{
    Move, WORK, brain,
    brain::Packed,
    confirm, history, locked, parcel,
    parcel::{Answer, Files, From, Held, Parcel, Piece, Receipt, Tree},
    put, rested, scratch, send,
    state::{Event, State, next},
    tell,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask},
    mochis::{self, Mochi, away},
    router::{Ctx, Routes},
    store::{Db, Tx},
    threads, turns,
};
use api::{
    MochiId, ThreadId,
    mochis::{MochiParams, Standing},
    moves::{
        CancelMochi, Cancelled, Leaving, Link, MochiMoveParams, MochiMoved, MoveMochi, Preview, PreviewMochi,
        PreviewParams, QueueMochi, Target,
    },
    threads::Thread,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::collections::HashSet;
use tokio::task::spawn_blocking;

/// How often what changed on the way is sent after it, and how many answers in a row may take nothing.
const ROUNDS: usize = 3;
/// What a core says that knows no moves of mochis.
const TOO_OLD: &str = "operation: expected";

pub fn routes(routes: &mut Routes) {
    routes.call::<MoveMochi, _>(|ctx, asked| async move { tokio::spawn(go(ctx, asked)).await? });
    routes.write::<QueueMochi>(|tx, asked| {
        let now = wish(tx, asked)?;
        rested(tx, now.thread)?;
        leaving(&now).ok_or_else(|| Error::Refused("This mochi has moved.".into()))
    });
    routes.write::<CancelMochi>(|tx, MochiParams { agent_id }| {
        let thread = tx.get::<Mochi>(agent_id)?.thread();
        let waits = tx.find::<Move>(thread)?.filter(|now| now.state == State::Waiting);
        if let Some(now) = &waits {
            tell(tx, thread, &now.request, Event::Dropped)?;
        }
        Ok(Cancelled { cancelled: waits.is_some() })
    });
    routes.call::<PreviewMochi, _>(preview);
}

/// The machine a person names: by its name, its id or the start of it.
fn named(db: &Db, app: &App, typed: &str) -> Result<Member> {
    let fold = |name: &str| name.trim().to_lowercase().replace('-', " ");
    let others = group::others(db, app)?;
    let is_start = |id: &str| typed.len() >= 6 && id.starts_with(typed);
    let is_it = |member: &&Member| fold(&member.card.name) == fold(typed) || is_start(&member.card.core_id);
    match &others.iter().filter(is_it).collect::<Vec<_>>()[..] {
        [one] => Ok((*one).clone()),
        [] => refuse!("There is no machine {typed} in this group"),
        _ => refuse!("Several machines are named {typed}: give the start of the id of one"),
    }
}

/// What a mochi does while it waits to leave, or for the word of the other machine.
fn leaving(now: &Move) -> Option<Leaving> {
    let is_leaving = matches!(now.state, State::Waiting | State::Sending | State::Confirming { .. });
    let (agent_id, to) = (now.mochi?, now.to.as_ref()?);
    let (machine, request_id) = (to.core_id.clone(), now.request.clone());
    is_leaving.then_some(Leaving { agent_id, machine, request_id, at: now.at })
}

pub fn leaving_of(db: &Db, thread: ThreadId) -> Result<Option<Leaving>> {
    Ok(db.find::<Move>(thread)?.as_ref().and_then(leaving))
}

/// The conversation of a mochi, or one that works for it, where a turn runs or waits. Its memory learns in one of those
/// after its own turn, and writes in the folder that would go.
pub fn at_work(db: &Db, thread: ThreadId) -> Result<Option<Thread>> {
    for id in threads::family(db, thread)? {
        if !turns::is_free(db, id)? {
            return db.find(id);
        }
    }
    Ok(None)
}

fn refuse_at_work(db: &Db, thread: ThreadId) -> Result<()> {
    let Some(Thread { id, title, status, .. }) = at_work(db, thread)? else { return Ok(()) };
    let why = if id == thread {
        format!("{title} has a turn running or queued; stop it or let it end before moving the mochi")
    } else {
        format!("\"{title}\" ({id}) still works for the mochi; stop it or let it end before moving the mochi")
    };
    let about = json!({ "threadId": thread, "busyThreadId": id, "reason": "turn-in-flight", "status": status });
    Err(Error::Because(why, about))
}

/// Writes down that a mochi goes to a machine, or finds that it does.
fn wish(tx: &mut Tx, asked: MochiMoveParams) -> Result<Move> {
    let mochi = tx.get::<Mochi>(asked.agent_id)?;
    let member = named(tx, tx.app, &asked.machine)?;
    let name = mochi.name();
    if mochi.profile.own.status == Standing::Archived {
        refuse!("{name} is archived; restore it before moving it");
    }
    let thread = tx.get::<Thread>(mochi.thread())?;
    let before = tx.find::<Move>(thread.id)?;
    let core_id = member.card.core_id;
    if let Some(why) = locked(&thread) {
        let is_same = |to: &Target| to.core_id == core_id;
        return match before {
            Some(now) if now.to.as_ref().is_some_and(is_same) => Ok(now),
            _ => refuse!("{why}"),
        };
    }
    let target = Target { core_id, machine: member.card.name, project_id: String::new(), project: String::new() };
    let request = asked.request_id.unwrap_or_else(|| String::from_utf8_lossy(&api::random::<24>("mov_")).into());
    if request.trim().is_empty() || request.chars().count() > 160 {
        return Err(Error::Invalid("requestId: expected 1 to 160 characters".into()));
    }
    let (thread, mochi) = (thread.id, Some(asked.agent_id));
    let now = Move { thread, to: Some(target), request, state: State::Waiting, mochi, at: tx.now };
    put(tx, &now)?;
    Ok(now)
}

/// Moves a mochi while its person looks on. Whatever becomes of that, the move goes on from its row.
async fn go(Ctx { app, .. }: Ctx, asked: MochiMoveParams) -> Result<MochiMoved> {
    if let Some(done) = app.read(|view| done(view, &asked))? {
        return Ok(done);
    }
    let agent_id = asked.agent_id;
    let now = app.write(|tx| {
        let mut now = wish(tx, asked)?;
        if now.state == State::Waiting {
            refuse_at_work(tx, now.thread)?;
            now.state = next(now.state, Event::Rested).0;
            put(tx, &now)?;
        }
        Ok(now)
    })?;
    let Some(to) = now.to.clone() else { refuse!("The mochi goes nowhere") };
    if now.state == State::Sending {
        send(app, now.clone(), to.clone()).await;
    }
    let member = app.read(|view| group::member(view, &to.core_id))?;
    let _ = confirm(app, &member).await;
    match app.read(|view| view.get::<Move>(now.thread))?.state {
        State::Moved { thread } => Ok(moved(agent_id, to.core_id, thread.thread_id)),
        State::Failed { reason } => Err(Error::Refused(reason)),
        State::Confirming { reason } => Err(Error::Unavailable(format!(
            "{} did not say that it has the mochi ({reason}); it is asked again until it does, and the mochi waits here",
            to.machine
        ))),
        _ => refuse!("The mochi has not moved"),
    }
}

fn moved(agent_id: MochiId, machine: String, thread_id: String) -> MochiMoved {
    MochiMoved { agent_id, machine, thread_id, project_ids: vec![], group_projects: vec![] }
}

/// What came of a move that is asked for once more after it was done.
fn done(db: &Db, asked: &MochiMoveParams) -> Result<Option<MochiMoved>> {
    let Some(request) = &asked.request_id else { return Ok(None) };
    let found = db.rows::<Move>("WHERE state = 'moved' AND data ->> 'request' = ?1", [request])?.pop();
    Ok(found.and_then(|found| match (found.state, found.mochi, found.to) {
        (State::Moved { thread }, Some(id), Some(to)) => Some(moved(id, to.core_id, thread.thread_id)),
        _ => None,
    }))
}

async fn preview(Ctx { app, .. }: Ctx, asked: PreviewParams) -> Result<Preview> {
    let (mochi, titles, os, left, blocked) = app.read(|view| {
        let mochi = view.get::<Mochi>(asked.agent_id)?;
        let member = asked.machine.as_deref().map(|typed| named(view, app, typed)).transpose()?;
        let mut left = away::left(view, app, &mochi)?;
        left.messages = history(view, mochi.thread())?.omitted;
        let blocked = view.find::<Thread>(mochi.thread())?.as_ref().and_then(locked);
        let blocked = blocked.or(away::facts(view, asked.agent_id).err().map(|error| error.problem().message));
        Ok((mochi, away::titles(view, asked.agent_id)?, member.and_then(|it| it.card.os), left, blocked))
    })?;
    let packed = pack(&mochi, os.as_deref()).await;
    let (brain, plain, problem) = match packed {
        Ok((packed, open)) => (packed.manifest.contents(open), packed.manifest.is_plain(), blocked),
        Err(error) => (Default::default(), true, Some(error.problem().message)),
    };
    Ok(Preview { thread_titles: titles, brain, plain, left, problem })
}

/// All of the folder of a mochi, and how much its open list has.
async fn pack(mochi: &Mochi, os: Option<&str>) -> Result<(Packed, usize)> {
    let (folder, name) = (mochi.brain.clone(), mochi.name().to_string());
    // Who does not say what it runs gets only what every system can write.
    let os = match os {
        Some("linux") => "linux",
        Some("macos" | "darwin") => "macos",
        _ => "windows",
    };
    spawn_blocking(move || Ok((brain::pack(&folder, os, &name)?, mochis::open_items(&folder)?))).await?
}

/// Everything that crosses for a mochi as it is now.
async fn parcel(app: &'static App, now: &Move, member: &Member) -> Result<(Parcel, Packed)> {
    let Some(id) = now.mochi else { refuse!("This conversation is not that of a mochi") };
    let mochi = app.read(|view| view.get::<Mochi>(id))?;
    let (packed, _) = pack(&mochi, member.card.os.as_deref()).await?;
    let files = &packed.manifest;
    let tree = Tree { manifest: packed.print.clone(), files: files.files.len(), bytes: files.bytes() };
    let mut parcel = app.read(|view| {
        let history = history(view, now.thread)?;
        let mut left = away::left(view, app, &mochi)?;
        left.messages = history.omitted;
        Ok(Parcel {
            v: 2,
            request_id: now.request.clone(),
            from: From { core_id: app.keys.id.clone(), name: group::own_name() },
            profile: away::profile(app, &mochi.profile.own, id),
            settings: away::settings(&mochi),
            brain: Default::default(),
            tree: Some(tree),
            routines: away::routines(view, id)?,
            history,
            facts: away::facts(view, id)?,
            left: Some(left),
        })
    })?;
    if serde_json::to_vec(&parcel)?.len() > parcel::WHOLE && parcel.profile.picture.take().is_some() {
        parcel.left.iter_mut().for_each(|left| left.picture = true);
    }
    let weight = serde_json::to_vec(&parcel)?.len();
    if weight > parcel::WHOLE {
        refuse!("{} comes to {weight} bytes, more than a move carries; shorten its instructions first", mochi.name());
    }
    Ok((parcel, packed))
}

/// Sends the files of a mochi, which make nothing there yet.
pub async fn hand_over(app: &'static App, now: &Move, to: &Target) -> Result<()> {
    let member = app.read(|view| group::member(view, &to.core_id))?;
    let (_, packed) = parcel(app, now, &member).await?;
    upload(app, &member, &now.request, &packed, packed.blobs.keys().cloned().collect()).await
}

async fn files(app: &'static App, member: &Member, asked: Files) -> Result<Held> {
    ask::ask_within::<ask::MochiFiles>(app, member, &asked, WORK).await.map_err(|error| too_old(error, member))
}

fn too_old(error: Error, member: &Member) -> Error {
    match error {
        Error::Refused(why) if why.starts_with(TOO_OLD) => Error::Refused(format!(
            "Update Boite on {}: it cannot take a mochi from another machine yet",
            member.card.name
        )),
        error => error,
    }
}

/// Sends the files that a machine lacks, each from where it is there.
async fn upload(app: &'static App, member: &Member, request: &str, packed: &Packed, wanted: Vec<String>) -> Result<()> {
    let asked = |ask, pieces| Files { v: 1, request_id: request.into(), ask, pieces };
    let mut there = files(app, member, asked(Some(wanted.clone()), None)).await?;
    let mut missing: HashSet<String> = wanted.into_iter().collect();
    let mut stalls = 0;
    loop {
        let before = missing.len();
        missing.retain(|sha| !there.held.contains(sha));
        if missing.is_empty() {
            return Ok(());
        }
        let pieces = pieces(packed, &missing, &there);
        let sent: u64 = there.at.values().sum();
        let now = files(app, member, asked(None, Some(pieces))).await?;
        let is_further = missing.len() < before || !now.held.is_empty() || now.at.values().sum::<u64>() > sent;
        stalls = if is_further { 0 } else { stalls + 1 };
        if stalls == ROUNDS {
            return Err(Error::Unavailable(format!("{} takes none of the files of the mochi", member.card.name)));
        }
        there = now;
    }
}

/// As much of the missing files as goes in one request.
fn pieces(packed: &Packed, missing: &HashSet<String>, there: &Held) -> Vec<Piece> {
    let mut room = parcel::PIECE;
    let mut pieces = vec![];
    for sha in missing {
        let Some(bytes) = packed.blobs.get(sha).filter(|_| room > 0) else { continue };
        let offset = there.at.get(sha).map_or(0, |at| (*at as usize).min(bytes.len()));
        let data = &bytes[offset..bytes.len().min(offset + room)];
        room -= data.len();
        let (size, offset, data) = (bytes.len() as u64, offset as u64, BASE64_STANDARD.encode(data));
        pieces.push(Piece { sha: sha.clone(), size, offset, data });
    }
    pieces
}

/// Has a machine take the mochi, with what it lacks of it.
async fn deliver(app: &'static App, member: &Member, parcel: &Parcel, packed: &Packed) -> Result<Receipt> {
    for _ in 0..ROUNDS {
        let answer = ask::ask_within::<ask::MoveMochi>(app, member, parcel, WORK).await;
        match answer.map_err(|error| too_old(error, member))? {
            Answer::Here(receipt) => return Ok(receipt),
            // What it refuses of the files says nothing of the mochi, which may be there.
            Answer::Missing { missing } => upload(app, member, &parcel.request_id, packed, missing)
                .await
                .map_err(|error| Error::Unavailable(error.problem().message))?,
        }
    }
    Err(Error::Unavailable(format!("{} still lacks files of the mochi", member.card.name)))
}

/// Has the move of a mochi end, and says why if it does not. One question at a time: the next one may be needless.
pub async fn ask(app: &'static App, member: &Member, now: &Move) -> Result<Option<String>> {
    let _alone = app.repositories.lock(scratch(app, &now.request)).await;
    let found = app.read(|view| view.find::<Move>(now.thread))?;
    let is_open = |it: &Move| it.request == now.request && matches!(it.state, State::Confirming { .. });
    if !found.as_ref().is_some_and(is_open) {
        return Ok(None);
    }
    let Some(event) = settle(app, member, now).await else { return Ok(None) };
    let why = if let Event::Silent(why) = &event { Some(why.clone()) } else { None };
    app.write(|tx| tell(tx, now.thread, &now.request, event))?;
    Ok(why)
}

/// Asks a machine to have a mochi live there, and leaves this one once it has all of it as it is here. Otherwise says
/// what became of that.
async fn settle(app: &'static App, member: &Member, now: &Move) -> Option<Event> {
    match try_settle(app, member, now).await {
        Ok(why) => why.map(Event::Silent),
        // Out of the group, a machine is refused before it is heard.
        Err(Error::Refused(why)) if why != ask::OUT => Some(Event::Refused(why)),
        Err(error) => Some(Event::Silent(error.problem().message)),
    }
}

/// Why nobody knows yet, unless it left.
async fn try_settle(app: &'static App, member: &Member, now: &Move) -> Result<Option<String>> {
    // What keeps it from being packed is found here, and refuses nothing over there.
    let ours = |error: Error| Error::Unavailable(error.problem().message);
    for _ in 0..ROUNDS {
        let (parcel, packed) = parcel(app, now, member).await.map_err(ours)?;
        let receipt = deliver(app, member, &parcel, &packed).await?;
        let is_gone = receipt.gone == Some(true);
        if receipt.agent_id != parcel.profile.id || (!is_gone && receipt.refused.is_some()) {
            let why = receipt.refused.unwrap_or_else(|| "it answered for another mochi".into());
            return Ok(Some(why));
        }
        if !is_gone && receipt.brain.as_ref() != Some(&packed.print) {
            return Ok(Some("it does not have the whole folder of the mochi".into()));
        }
        let mochi = app.read(|view| view.get::<Mochi>(parcel.profile.id)).map_err(ours)?;
        let (again, _) = pack(&mochi, member.card.os.as_deref()).await.map_err(ours)?;
        let link = Link {
            thread_id: receipt.thread_id,
            title: mochi.name().into(),
            project_id: String::new(),
            project: String::new(),
            machine: Some(member.card.name.clone()),
        };
        // Compared where it leaves: nothing changes between the two.
        let left = app.write(|tx| {
            let is_same = is_gone || (again.print == packed.print && away::is_same(tx, &parcel)?);
            if is_same {
                tell(tx, now.thread, &now.request, Event::Published(link))?;
            }
            Ok(is_same)
        });
        if left.map_err(ours)? {
            return Ok(None);
        }
    }
    Ok(Some("the mochi kept changing while it moved".into()))
}
