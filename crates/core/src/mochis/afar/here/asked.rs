//! What a mochi of another machine asks for, one conversation at a time: to read them, to act on one, to write to it.

use super::{KEPT, Visitor, enter, named};
use crate::{
    App, Caller,
    error::{Result, refuse},
    group::Member,
    letters,
    mochis::{
        afar::{version, wire},
        resident,
    },
    router::Ctx,
    talk,
    team::far::threads as starts,
    words::text,
};
use api::{
    ThreadId,
    letters::{Correspondent, Letter, Mode, Origin},
    residents::{ActParams, AnswerParams, ReadParams},
    talk::LONGEST,
    threads::ThreadStatus,
};
use serde_json::{Value, json};

/// `bot.threads`
pub async fn threads(app: &'static App, from: Member, asked: wire::Threads) -> Result<wire::Rows> {
    app.write(|tx| {
        let Visitor { lease, .. } = enter(tx, &from, asked.lease)?;
        let projects = match &asked.project {
            Some(name) => named(tx, &lease, name)?,
            None if lease.all => resident::open_projects(tx)?,
            None => vec![],
        };
        if let Some(name) = asked.project.filter(|_| projects.is_empty()) {
            refuse!("bot.threads.project: {name} is not an open project available to {} here", lease.name);
        }
        if asked.check_only {
            return Ok(wire::Rows::May(lease.all));
        }
        Ok(wire::Rows::Are(resident::rows(tx, &projects, asked.archived)?))
    })
}

fn about(lease: &wire::Lease, target: ThreadId) -> ReadParams {
    ReadParams { thread_id: lease.thread_id, target, machine: None }
}

/// `bot.thread`
pub async fn thread(app: &'static App, from: Member, asked: wire::Thread) -> Result<Value> {
    app.write(|tx| {
        let steward = enter(tx, &from, asked.lease)?.steward();
        let (_, thread) = steward.led(tx, "bot.thread", asked.target)?;
        let mut told = json!(resident::detail(tx, &thread)?);
        told["revision"] = json!(version(tx)?);
        Ok(told)
    })
}

fn nobody(app: &'static App) -> Ctx {
    Ctx { app, caller: Caller::Core, client: starts::NOBODY }
}

/// `bot.act`
pub async fn act(app: &'static App, from: Member, asked: wire::Act) -> Result<wire::Done> {
    let wire::Act { lease, target, action, title, project, recovery } = asked;
    let asked = ActParams { on: about(&lease, target), action, title, project, recovery };
    let steward = app.write(|tx| enter(tx, &from, lease))?.steward();
    let row = resident::act_as(nobody(app), &steward, "bot.act", asked).await?;
    let revision = app.write(version)?;
    Ok(wire::Done { ok: None, thread: Some(row), revision })
}

/// `bot.answer`
pub async fn answer(app: &'static App, from: Member, asked: wire::Answer) -> Result<wire::Done> {
    let wire::Answer { lease, target, question_id, option_ids, text, skip } = asked;
    let asked = AnswerParams { on: about(&lease, target), question_id, option_ids, text, skip: Some(skip) };
    app.write(|tx| {
        let steward = enter(tx, &from, lease)?.steward();
        resident::answer_as(tx, &steward, "bot.answer", asked)?;
        let thread = Some(resident::row(tx, &tx.get(target)?)?);
        Ok(wire::Done { ok: Some(true), thread, revision: version(tx)? })
    })
}

/// `bot.send`: a letter that is read as that of the mochi, never as words of its person.
pub async fn send(app: &'static App, from: Member, asked: wire::Send) -> Result<wire::Sent> {
    let wire::Send { lease, target, text: said, id } = asked;
    let (said, id) = (text("bot.send.text", &said, LONGEST, true)?, text("bot.send.id", &id, 100, true)?);
    app.write(|tx| {
        let visitor = enter(tx, &from, lease)?;
        let (_, thread) = visitor.clone().steward().led(tx, "bot.send", target)?;
        let ends = (from.card.core_id.clone(), visitor.lease.thread_id.into());
        match letters::find(tx, &id)? {
            Some(known) => {
                let before = (known.from.core_id, known.from.thread_id);
                if before != ends || known.to.thread_id != target || known.text != said {
                    refuse!("bot.send.id: already used for different content");
                }
            }
            None if thread.archived => refuse!("bot.send.target: {target} is archived; unarchive it first"),
            None => {
                let letter = letters::new(tx, id.clone(), Origin::Resident, &thread, &thread, said);
                let writer = Correspondent {
                    core_id: ends.0,
                    thread_id: ends.1,
                    title: visitor.lease.name.clone(),
                    machine: from.card.name.clone(),
                    status: ThreadStatus::Idle,
                    mode: Mode::Brief,
                    ..letter.from
                };
                visitor.follow(tx, target, false)?;
                talk::post(tx, Letter { from: writer, expires_at: tx.now + KEPT, ..letter })?;
            }
        }
        Ok(wire::Sent {
            id,
            status: "received".into(),
            followed: Some(visitor.follows(tx, target)?),
            thread: Some(resident::row(tx, &tx.get(target)?)?),
            revision: version(tx)?,
        })
    })
}
