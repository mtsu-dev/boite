//! What an agent publishes in its conversation: a file as it is now, or the [proof](proof) of what it says.
//!
//! What it publishes is one more file among the [attachments], held by the message that shows it. A small one is a file
//! like that of a prompt. A large one never travels with its message, and is fetched by a [ticket](tickets).

pub mod answers;
pub mod previews;
mod proof;
pub mod views;

use crate::{
    App, attachments,
    error::{Error, Result, refuse},
    files, messages,
    router::{Ctx, Routes},
    store::{Db, Tx, View},
    tickets::{self, Given},
    turns, words,
};
use api::{
    MessageId, ThreadId, TurnId,
    artifacts::{
        Block, Check, ClosePreview, Fetched, HEAVIEST, Preview, Prove, ProveParams, Publish, Read, ReadParams,
        View as Show,
    },
    attachments::LARGEST,
    files::FileParams,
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
    routes.call::<Show, _>(views::view);
    routes.call::<Check, _>(views::check);
    routes.call::<Block, _>(|ctx, asked| async move { views::block(ctx, &asked.html) });
    routes.call::<Preview, _>(previews::open);
    routes.call::<ClosePreview, _>(previews::close);
}

async fn publish(ctx: Ctx, FileParams { thread_id, path }: FileParams) -> Result<Message> {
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
            if path.trim().is_empty() {
                return proof::invalid("path", "expected a file of the folder of the conversation");
            }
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
        Part::Artifact(artifact(file, name, Some(source), mime_type))
    })
}

/// The copy of a file of the folder, after its name, its path there and its type.
fn copied(app: &'static App, cwd: &Path, path: &str, most: u64) -> Result<(String, String, String, Stored)> {
    let (found, metadata) = files::existing(cwd, path)?;
    if !metadata.is_file() {
        refuse!("{path} is not a file.");
    }
    let name = found.relative.rsplit('/').next().unwrap_or_default().to_string();
    let extension = words::extension(&name);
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

fn artifact(file: Stored, name: String, source: Option<String>, mime_type: String) -> Artifact {
    Artifact {
        id: file.id,
        mime_type,
        name,
        source,
        answer_paths: vec![],
        window_capture: None,
        view: None,
        outline: Outline { data_deferred: None, ..file.outline },
    }
}

/// The private copy of the picture of a window.
pub fn of_window(file: Stored, name: String) -> Artifact {
    Artifact { window_capture: Some(true), ..artifact(file, name, None, "image/png".into()) }
}

/// Says something in the turn that runs, or in the last one.
pub fn say_now(tx: &mut Tx, thread: ThreadId, parts: &[Part]) -> Result<Message> {
    let turn = last_turn(tx, thread)?;
    say(tx, thread, turn, parts)
}

pub fn last_turn(db: &Db, thread: ThreadId) -> Result<TurnId> {
    match turns::last_begun(db, thread)? {
        Some(turn) => Ok(turn.id),
        None => refuse!("This needs a conversation with a turn: there is no answer to add it to yet."),
    }
}

/// Nothing is published in a conversation that is put away.
fn in_use(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived {
        refuse!("This needs an active thread: bring this conversation back first.");
    }
    Ok(())
}

fn say(tx: &mut Tx, thread: ThreadId, turn: TurnId, parts: &[Part]) -> Result<Message> {
    in_use(tx, thread)?;
    let (id, state) = (MessageId::new(), MessageState::Complete);
    let head = Head { id, thread_id: thread, turn_id: turn, role: Role::Assistant, state, created_at: tx.now };
    messages::publish(tx, head, parts)
}

async fn read(ctx: Ctx, asked: ReadParams) -> Result<Fetched> {
    spawn_blocking(move || {
        let app = ctx.app;
        let (file, Artifact { name, mime_type, view, .. }) = app.read(|view| find(view, &asked))?;
        let bytes = file.bytes();
        let given = attachments::given(app, asked.thread_id, &file, (mime_type, name.clone()), asked.copy)?;
        let mime_type = given.mime.clone();
        let url = if asked.copy.ticket == Some(false) {
            let Given { path, mime, .. } = given;
            words::data_url(&mime, &fs::read(path)?)
        } else {
            // A small copy is what it was: one address does for as long as somebody asks. Each frame of a page has its
            // own, without which it would not load again.
            let url = if asked.copy.preview_max.is_some() {
                tickets::lasting(app, given)
            } else {
                tickets::renewed(app, given, asked.renew.as_deref())
            };
            if asked.view && view.is_some() { url.replace(tickets::ROUTE, views::ROUTE) } else { url }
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

fn is_page(path: &str) -> bool {
    web(path).is_some_and(|mime| mime.starts_with(views::MIME))
}

/// The type of a file a page may need, by its name. Nothing for the others: they are not given to a page.
fn web(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        other => Some(files::mime(other)).filter(|mime| !mime.starts_with("application/"))?,
    })
}
