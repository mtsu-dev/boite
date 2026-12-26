//! A mochi that leaves this machine. It goes the way of a conversation, from the same row and by the same steps: its
//! files are sent first, then the question that makes it live there carries all the rest.
//!
//! That question may be asked for long, and nothing of it may be older than the mochi: an answer counts only if what
//! was sent is still what is here, down to the print of the folder. Otherwise it is asked again with what is new.

use super::{
    Move, WORK,
    brain::{self, Packed},
    confirm, history, locked,
    parcel::{self, Answer, Files, From, Held, Parcel, Piece, Tree},
    plain, put, rested, send,
    state::{Event, State, next, target},
    tell,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask},
    mochis::{self, Mochi, away},
    router::{Ctx, Routes},
    store::{Db, Tx},
    team, threads, token, turns,
};
use api::{
    Cancelled, MochiId, ThreadId,
    mochis::{MochiParams, Standing},
    moves::{
        CancelMochi, Leaving, Link, MochiMoveParams, MochiMoved, MoveMochi, Preview, PreviewMochi, PreviewParams,
        QueueMochi, Target,
    },
    threads::Thread,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use host::task::spawn_blocking;
use serde_json::json;
use std::collections::HashSet;

/// How often it is asked at a time, with the files that lacked or what changed on the way, and how many answers in a
/// row may take nothing.
const ROUNDS: usize = 6;
/// What a core says that knows no moves of mochis.
const TOO_OLD: &str = "operation: expected";

pub fn routes(routes: &mut Routes) {
    routes.call::<MoveMochi, _>(|ctx, asked| async move { host::task::spawn(go(ctx, asked)).await? });
    routes.write::<QueueMochi>(queue);
    routes.write::<CancelMochi>(|tx, MochiParams { agent_id }| {
        let thread = tx.get::<Mochi>(agent_id)?.thread();
        let waits = tx.find::<Move>(thread)?.filter(|now| matches!(now.state, State::Waiting { .. }));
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
    let own = group::own_name();
    let is_it = |member: &&Member| fold(&member.card.name) == fold(typed) || is_start(&member.card.core_id);
    let no = |why: String| Err(Error::Because(format!("agents.move.machine: {why}"), json!({ "field": "machine" })));
    match &others.iter().filter(is_it).collect::<Vec<_>>()[..] {
        [one] => Ok((*one).clone()),
        [] if is_start(&app.keys.id) || fold(&own) == fold(typed) => no(format!("{own} is this machine")),
        [] => {
            let names: Vec<_> = others.iter().map(|member| member.card.name.as_str()).collect();
            let known =
                if names.is_empty() { "it has no other".into() } else { format!("it has {}", names.join(", ")) };
            no(format!("no machine {typed} in this group; {known}"))
        }
        several => no(format!("{} machines are named {typed}: give the start of the id of one", several.len())),
    }
}

/// What a mochi does while it waits to leave, or for the word of the other machine.
fn leaving(now: &Move) -> Option<Leaving> {
    let is_leaving = matches!(now.state, State::Waiting { .. } | State::Moving { .. } | State::Confirming { .. });
    let (agent_id, to) = (now.mochi?, target(&now.state)?);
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
        if let Some(elsewhere) = team::far::at_work(db, id)? {
            return Ok(Some(elsewhere));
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

fn refuse_archived(mochi: &Mochi) -> Result<()> {
    if mochi.profile.own.status == Standing::Archived {
        refuse!(
            { "says": "mochi-archived", "name": mochi.name(), "field": "agentId" },
            "agents.move: {} is archived; restore it before moving it", mochi.name()
        );
    }
    Ok(())
}

/// One goes to a machine once it rests.
pub fn queue(tx: &mut Tx, asked: MochiMoveParams) -> Result<Leaving> {
    let now = wish(tx, asked)?;
    rested(tx, now.thread)?;
    leaving(&now).ok_or_else(|| Error::Because("This mochi has moved.".into(), json!({ "says": "mochi-moved" })))
}

/// Writes down that a mochi goes to a machine, or finds that it does.
fn wish(tx: &mut Tx, asked: MochiMoveParams) -> Result<Move> {
    let mochi = tx.get::<Mochi>(asked.agent_id)?;
    let member = named(tx, tx.app, &asked.machine)?;
    refuse_archived(&mochi)?;
    let thread = tx.get::<Thread>(mochi.thread())?;
    let before = tx.find::<Move>(thread.id)?;
    let core_id = member.card.core_id;
    if let Some(why) = locked(&thread) {
        return match before {
            Some(now) if target(&now.state).is_some_and(|to| to.core_id == core_id) => Ok(now),
            _ => Err(Error::Because(why, json!({ "field": "agentId", "reason": "moving" }))),
        };
    }
    let to = Target { core_id, machine: member.card.name, project_id: String::new(), project: String::new() };
    let request = asked.request_id.unwrap_or_else(|| token::id::<24>("mov_"));
    if request.trim().is_empty() || request.chars().count() > 160 {
        return Err(Error::Invalid("requestId: expected 1 to 160 characters".into()));
    }
    let (thread, mochi) = (thread.id, Some(asked.agent_id));
    let now = Move { thread, request, state: State::Waiting { target: to }, mochi, at: tx.now, again: None };
    put(tx, &now)?;
    Ok(now)
}

/// Moves a mochi while its person looks on. Whatever becomes of that, the move goes on from its row.
async fn go(Ctx { app, .. }: Ctx, asked: MochiMoveParams) -> Result<MochiMoved> {
    // Asked for once more, after it was done.
    let done = "WHERE state = 'moved' AND data ->> 'mochi' = ?1 AND data ->> 'request' = ?2";
    let done = app.read(|view| view.rows::<Move>(done, (asked.agent_id, &asked.request_id)))?.pop();
    if let Some(done) = done {
        return outcome(done);
    }
    let now = app.write(|tx| {
        let mut now = wish(tx, asked)?;
        if matches!(now.state, State::Waiting { .. }) {
            refuse_at_work(tx, now.thread)?;
            now.state = next(now.state, Event::Rested).0;
            put(tx, &now)?;
        }
        Ok(now)
    })?;
    if matches!(now.state, State::Moving { .. }) {
        send(app, now.clone(), true).await;
    }
    if let Some(to) = target(&now.state) {
        let member = app.read(|view| group::member(view, &to.core_id))?;
        let _ = confirm(app, &member).await;
    }
    outcome(app.read(|view| view.get::<Move>(now.thread))?)
}

/// What became of a move, for whoever asked for it.
fn outcome(now: Move) -> Result<MochiMoved> {
    let Some(agent_id) = now.mochi else { refuse!("This conversation is not that of a mochi") };
    match now.state {
        State::Moved { target: Target { core_id: machine, .. }, thread: Link { thread_id, .. } } => {
            Ok(MochiMoved { agent_id, machine, thread_id, project_ids: vec![], group_projects: vec![] })
        }
        State::Failed { reason, .. } => Err(Error::Refused(reason)),
        State::Confirming { target, reason } => Err(Error::Unavailable(format!(
            "{} did not say that it has the mochi ({reason}); it is asked again until it does, and the mochi waits here",
            target.machine
        ))),
        _ => refuse!("The mochi has not moved"),
    }
}

async fn preview(Ctx { app, .. }: Ctx, asked: PreviewParams) -> Result<Preview> {
    let (mochi, titles, os, left, locked) = app.read(|view| {
        let mochi = view.get::<Mochi>(asked.agent_id)?;
        let member = asked.machine.as_deref().map(|typed| named(view, app, typed)).transpose()?;
        let mut left = away::left(view, app, &mochi)?;
        left.messages = history(view, mochi.thread())?.omitted;
        let locked = view.find::<Thread>(mochi.thread())?.as_ref().and_then(locked);
        Ok((mochi, away::titles(view, asked.agent_id)?, member.and_then(|it| it.card.os), left, locked))
    })?;
    // Nothing of one put away is weighed: it does not go.
    let packed = match refuse_archived(&mochi) {
        Ok(()) => pack(&mochi, os.as_deref()).await,
        Err(archived) => Err(archived),
    };
    let why = |error: Error| Some(error.problem().message);
    let (packed, open) = match packed {
        Ok(packed) => packed,
        Err(error) => {
            let problem = why(error);
            return Ok(Preview { thread_titles: titles, brain: Default::default(), plain: true, left, problem });
        }
    };
    let (brain, plain) = (packed.manifest.contents(open), packed.manifest.is_plain());
    // What else would keep it here, or its picture.
    let (left, problem) = match parcel(app, "preview", &mochi, &packed) {
        Ok(parcel) => (parcel.left.unwrap_or(left), locked),
        Err(error) => (left, locked.or(why(error))),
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
async fn whole(app: &'static App, now: &Move, id: MochiId, member: &Member) -> Result<(Parcel, Packed)> {
    let mochi = app.read(|view| view.get::<Mochi>(id))?;
    let (packed, _) = pack(&mochi, member.card.os.as_deref()).await?;
    Ok((parcel(app, &now.request, &mochi, &packed)?, packed))
}

fn parcel(app: &'static App, request: &str, mochi: &Mochi, packed: &Packed) -> Result<Parcel> {
    let (id, files) = (mochi.profile.id, &packed.manifest);
    let tree = Tree { manifest: packed.print.clone(), files: files.files.len(), bytes: files.bytes() };
    let mut parcel = app.read(|view| {
        let history = history(view, mochi.thread())?;
        let mut left = away::left(view, app, mochi)?;
        left.messages = history.omitted;
        Ok(Parcel {
            v: 2,
            request_id: request.into(),
            from: From { core_id: app.keys.id.clone(), name: group::own_name() },
            profile: away::profile(app, mochi),
            settings: away::settings(mochi),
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
    Ok(parcel)
}

/// Sends the files of a mochi, which make nothing there yet.
pub async fn hand_over(app: &'static App, now: &Move, id: MochiId, member: &Member) -> Result<()> {
    let (parcel, packed) = whole(app, now, id, member).await?;
    if takes_text(app, member, &parcel, &packed).await? {
        return Ok(());
    }
    upload(app, member, &now.request, &packed, packed.blobs.keys().cloned().collect()).await
}

/// Whether a machine is older than the folders that move whole, for a mochi that has nothing more than such a one
/// takes.
async fn takes_text(app: &'static App, member: &Member, parcel: &Parcel, packed: &Packed) -> Result<bool> {
    let ask = Some(vec![packed.print.clone()]);
    let asked = Files { v: 1, request_id: parcel.request_id.clone(), ask, pieces: None };
    match ask::ask_within::<ask::MochiFiles>(app, member, &asked, WORK).await {
        Ok(_) => Ok(false),
        Err(Error::Refused(why)) if why.starts_with(TOO_OLD) => {
            let (machine, name) = (&member.card.name, &parcel.profile.name);
            if !packed.manifest.is_plain() {
                refuse!(
                    "First update Boite on {machine} to move {name} there: its brain holds more than its memory and \
                     rules, and that one takes nothing else"
                );
            }
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

async fn files(app: &'static App, member: &Member, asked: Files) -> Result<Held> {
    ask::ask_within::<ask::MochiFiles>(app, member, &asked, WORK).await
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
    let (mut room, mut pieces) = (parcel::PIECE, vec![]);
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

/// Asks a machine to have a mochi live there, and leaves this one once that one has all of it as it is here.
pub async fn publish(app: &'static App, now: &Move, id: MochiId, member: &Member) -> Result<Event> {
    let mut is_old = None;
    for _ in 0..ROUNDS {
        let (mut parcel, packed) = whole(app, now, id, member).await?;
        if is_old.is_none() {
            is_old = Some(takes_text(app, member, &parcel, &packed).await?);
        }
        if is_old == Some(true) {
            plain::fold(&mut parcel, &packed)?;
        }
        let answer = ask::ask_within::<ask::MoveMochi>(app, member, &parcel, WORK).await;
        let receipt = match answer.map_err(|error| too_old(error, member)) {
            Ok(Answer::Here(receipt)) => receipt,
            Ok(Answer::Missing { missing }) => {
                upload(app, member, &now.request, &packed, missing).await?;
                continue;
            }
            // Out of the group, a machine is refused before it is heard.
            Err(Error::Refused(why)) if why != ask::OUT => return Ok(Event::Refused(why)),
            Err(error) => return Err(error),
        };
        let is_gone = receipt.gone == Some(true);
        if receipt.agent_id != id {
            return Ok(Event::Silent("it answered for another mochi".into()));
        }
        if !is_gone
            && (receipt.refused.is_some() || is_old == Some(false) && receipt.brain.as_ref() != Some(&packed.print))
        {
            let why = receipt.refused.unwrap_or_else(|| "it does not have the whole folder of the mochi".into());
            return Ok(Event::Silent(why));
        }
        let mochi = app.read(|view| view.get::<Mochi>(id))?;
        let (again, _) = pack(&mochi, member.card.os.as_deref()).await?;
        let there = Event::Published(Link {
            thread_id: receipt.thread_id,
            title: mochi.name().into(),
            project_id: String::new(),
            project: String::new(),
            machine: Some(member.card.name.clone()),
        });
        // Compared where it leaves: nothing changes between the two.
        let has_left = app.write(|tx| {
            let is_same = is_gone || (again.print == packed.print && away::is_same(tx, &parcel)?);
            if is_same {
                tell(tx, now.thread, &now.request, there.clone())?;
            }
            Ok(is_same)
        })?;
        if has_left {
            return Ok(there);
        }
    }
    Ok(Event::Silent("the mochi kept changing while it moved".into()))
}
