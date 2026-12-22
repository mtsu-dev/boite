//! What an agent publishes in its conversation: a file as it is now, or the [proof](proof) of what it says.
//!
//! What it publishes is one more file among the [attachments], held by the message that shows it. A small one is a file
//! like that of a prompt. A large one never travels with its message, and is fetched by a [ticket](tickets).

pub mod answers;
mod proof;

use crate::{
    App, attachments,
    error::{Error, Result, refuse},
    files, messages,
    router::{Ctx, Routes},
    store::{Tx, View},
    tickets::{self, Given},
};
use api::{
    MessageId, ThreadId, TurnId,
    artifacts::{Fetched, HEAVIEST, Prove, ProveParams, Publish, PublishParams, Read, ReadParams},
    attachments::LARGEST,
    messages::{Artifact, File, Head, Message, MessageState, Outline, Part, Role},
    threads::Thread,
};
use attachments::Stored;
use std::{fs, io::Read as _, path::Path};
use tokio::task::spawn_blocking;

pub fn routes(routes: &mut Routes) {
    routes.call::<Publish, _>(publish);
    routes.call::<Prove, _>(prove);
    routes.call::<Read, _>(read);
}

async fn publish(ctx: Ctx, PublishParams { thread_id, path }: PublishParams) -> Result<Message> {
    let cwd = files::folder(ctx.app, thread_id).await?;
    spawn_blocking(move || {
        let part = kept(ctx.app, &cwd, &path)?;
        ctx.app.write(|tx| say_now(tx, thread_id, &[part]))
    })
    .await?
}

async fn prove(ctx: Ctx, asked: ProveParams) -> Result<Message> {
    let thread = asked.thread_id;
    let cwd = files::folder(ctx.app, thread).await?;
    spawn_blocking(move || {
        let mut parts = vec![ctx.app.read(|view| proof::find(view, &asked))?];
        if let Some(path) = &asked.path {
            parts.push(kept(ctx.app, &cwd, path)?);
        }
        ctx.app.write(|tx| say_now(tx, thread, &parts))
    })
    .await?
}

/// Keeps a file of the folder as it is now. Gives the part that shows it.
fn kept(app: &'static App, cwd: &Path, path: &str) -> Result<Part> {
    let (name, source, mime_type, file) = copied(app, cwd, path, HEAVIEST)?;
    Ok(if file.bytes() <= LARGEST {
        let (data, name) = (file.name(), Some(name));
        Part::File(File { mime_type, data, name, source: Some(source), outline: Outline::default() })
    } else {
        artifact(file, name, source, mime_type)
    })
}

/// The copy of a file of the folder, after its name, its path there and its type.
fn copied(app: &'static App, cwd: &Path, path: &str, most: u64) -> Result<(String, String, String, Stored)> {
    let (found, metadata) = files::existing(cwd, path)?;
    if !metadata.is_file() {
        refuse!("{path} is not a file.");
    }
    let name = found.relative.rsplit('/').next().unwrap_or_default().to_string();
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_lowercase();
    let mut mime = files::mime(&extension);
    if mime == "application/pdf" {
        let mut start = vec![];
        fs::File::open(&found.absolute)?.take(5).read_to_end(&mut start)?;
        if start != b"%PDF-" {
            mime = files::mime("");
        }
    }
    let file = attachments::copy(app, &found.absolute, &name, mime, most)?;
    Ok((name, found.relative, mime.into(), file))
}

fn artifact(file: Stored, name: String, source: String, mime_type: String) -> Part {
    Part::Artifact(Artifact {
        id: file.id,
        mime_type,
        name,
        source: Some(source),
        answer_paths: vec![],
        window_capture: None,
        outline: Outline { data_deferred: None, ..file.outline },
    })
}

/// Says something in the turn that runs, or in the last one.
fn say_now(tx: &mut Tx, thread: ThreadId, parts: &[Part]) -> Result<Message> {
    let last = "SELECT id FROM turns WHERE thread = ?1 AND status <> 'queued' ORDER BY rowid DESC LIMIT 1";
    match tx.one::<TurnId>(last, [thread])? {
        Some(turn) => say(tx, thread, turn, parts),
        None => refuse!("Nothing was said in this conversation yet: there is no answer to add this to."),
    }
}

fn say(tx: &mut Tx, thread: ThreadId, turn: TurnId, parts: &[Part]) -> Result<Message> {
    if tx.get::<Thread>(thread)?.archived {
        refuse!("This conversation is put away. Bring it back first.");
    }
    let (id, state) = (MessageId::new(), MessageState::Complete);
    let head = Head { id, thread_id: thread, turn_id: turn, role: Role::Assistant, state, created_at: tx.now };
    messages::publish(tx, head, parts)
}

async fn read(ctx: Ctx, asked: ReadParams) -> Result<Fetched> {
    spawn_blocking(move || {
        let app = ctx.app;
        let (file, Artifact { name, mime_type, .. }) = app.read(|view| find(view, &asked))?;
        let bytes = file.bytes();
        let given = attachments::given(app, &file, mime_type, name.clone(), asked.copy)?;
        let mime_type = given.mime.clone();
        let url = if asked.copy.ticket == Some(false) {
            let Given { path, mime, .. } = given;
            format!("data:{mime};base64,{}", files::base64(&fs::read(path)?))
        } else {
            tickets::lasting(app, given)
        };
        Ok(Fetched { url, bytes, mime_type, name })
    })
    .await?
}

/// A published file, by the message that shows it: its id alone opens nothing.
fn find(view: &View, asked: &ReadParams) -> Result<(Stored, Artifact)> {
    let message = messages::seq(view, asked.thread_id, asked.message_id)?;
    let parts = messages::heads(view, message)?;
    let shown = parts.iter().find_map(|part| match part.read() {
        Ok(Part::Artifact(artifact)) if artifact.id == asked.artifact_id => Some(artifact),
        _ => None,
    });
    let Some(artifact) = shown else { return Err(Error::missing("published file", &asked.artifact_id)) };
    let Some(file) = Stored::find(view, &artifact.id)? else {
        refuse!("This file is no longer on this machine.");
    };
    Ok((file, artifact))
}
