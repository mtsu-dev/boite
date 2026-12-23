//! Files that come in pieces. One is written as it comes, out of sight, and leaves with the client that was sending it.

use super::{
    holds::discard,
    in_background,
    keep::{keep, new_id},
    limits,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    hub::ClientId,
    router::Ctx,
    store::Db,
    token,
};
use api::{
    ById, DONE, Done, ThreadId,
    attachments::{AppendParams, Appended, BeginParams, MOST, PIECE, Sent},
    messages::{Attachment, Kind},
    threads::Thread,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};

/// What is left free for everything else on the disk.
const SPARE: u64 = 64 << 20;

/// A file of which a part is there. One that is complete stays here too, for its client to take it back.
pub struct Incoming {
    client: ClientId,
    /// What it will be. It has no bytes here.
    file: Attachment,
    bytes: u64,
    received: u64,
    draft: PathBuf,
}

impl Incoming {
    /// Whether more of it is to come.
    fn is_due(&self) -> bool {
        self.received < self.bytes
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        // It has moved if it is complete.
        let _ = fs::remove_file(&self.draft);
    }
}

pub fn folder(app: &App) -> PathBuf {
    app.dir.join("incoming")
}

/// Where a file is written until it is complete.
pub fn draft(app: &App) -> Result<PathBuf> {
    fs::create_dir_all(folder(app))?;
    Ok(folder(app).join(token::id::<24>("")))
}

/// Refuses what is too large for a message where nothing else is taken. The clients look for the word.
pub fn refuse_large(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.is_private() {
        let why = json!({ "inlineOnly": "incognito" });
        return Err(Error::Because("incognito conversations require inline files".into(), why));
    }
    Ok(())
}

pub async fn begin(ctx: Ctx, asked: BeginParams) -> Result<Sent> {
    let BeginParams { name, mime_type, bytes, thread_id } = asked;
    if name.is_empty() || bytes == 0 {
        return Err(Error::Invalid("attachments.begin: expected a file name and a size above 0".into()));
    }
    let file = Attachment { kind: Kind::File, mime_type, data: String::new(), name: Some(name) };
    limits::check(std::slice::from_ref(&file))?;
    if let Some(thread) = thread_id {
        ctx.app.read(|view| refuse_large(view, thread))?;
    }
    if host::room(&ctx.app.dir).is_some_and(|(free, _)| free < bytes.saturating_add(SPARE)) {
        refuse!("{}: not enough free space on this machine", limits::label(&file, 0));
    }
    let id = new_id();
    let draft = draft(ctx.app)?.with_file_name(&id);
    File::create_new(&draft)?;
    let item = Incoming { client: ctx.client, file, bytes, received: 0, draft };
    let mut incoming = ctx.app.incoming.lock();
    if incoming.values().filter(|other| other.client == ctx.client && other.is_due()).count() >= MOST {
        refuse!("Cannot start another upload now.");
    }
    wait(ctx, &mut incoming, id.clone(), item);
    Ok(Sent { id })
}

/// Waits for more of a file, unless its client left meanwhile. The list is under the lock that [`forget`] takes once the
/// client is gone, so none is left behind.
fn wait(ctx: Ctx, incoming: &mut HashMap<String, Incoming>, id: String, item: Incoming) {
    if ctx.app.hub.lock().knows(ctx.client) {
        incoming.insert(id, item);
    }
}

fn not_here() -> Error {
    Error::Denied("id: expected an active upload on this connection".into())
}

pub async fn append(ctx: Ctx, asked: AppendParams) -> Result<Appended> {
    in_background(move || {
        let AppendParams { id, offset, data } = asked;
        let piece = BASE64_STANDARD.decode(data).ok().filter(|piece| (1..=PIECE).contains(&piece.len()));
        let mut item = {
            let mut incoming = ctx.app.incoming.lock();
            let due =
                incoming.get(&id).filter(|item| item.client == ctx.client && item.is_due()).map(|item| item.received);
            match due {
                None => return Err(not_here()),
                Some(due) if due != offset => {
                    return Err(Error::Denied(format!("offset: expected {due} and no pending write")));
                }
                // Whatever fails from here on, the file is gone.
                Some(_) => incoming.remove(&id).expect("it was there"),
            }
        };
        let Some(piece) = piece.filter(|piece| piece.len() as u64 <= item.bytes - offset) else {
            let why = "data: expected a nonempty base64 chunk within the remaining size and 1 MiB";
            return Err(Error::Denied(why.into()));
        };
        match File::options().append(true).open(&item.draft).and_then(|mut draft| draft.write_all(&piece)) {
            Err(error) if error.kind() == io::ErrorKind::StorageFull => {
                refuse!("{}: not enough free space on this machine", limits::label(&item.file, 0))
            }
            written => written?,
        }
        item.received += piece.len() as u64;
        let offset = item.received;
        let file = if item.is_due() {
            None
        } else {
            let name = item.file.name.as_deref().unwrap_or_default();
            let data = keep(ctx.app, &item.draft, id.clone(), name, &item.file.mime_type)?.name();
            Some(Attachment { data, ..item.file.clone() })
        };
        wait(ctx, &mut ctx.app.incoming.lock(), id, item);
        Ok(Appended { offset, file })
    })
    .await
}

/// One that is complete leaves the disk, unless something named it.
pub async fn cancel(ctx: Ctx, ById { id }: ById) -> Result<Done> {
    in_background(move || {
        let mut incoming = ctx.app.incoming.lock();
        if incoming.get(&id).is_some_and(|item| item.client != ctx.client) {
            return Err(not_here());
        }
        let item = incoming.remove(&id);
        drop(incoming);
        if item.is_some_and(|item| !item.is_due()) {
            ctx.app.write(|tx| discard(tx, id))?;
        }
        Ok(DONE)
    })
    .await
}

/// A client left, and what it was sending with it.
pub fn forget(app: &App, client: ClientId) {
    app.incoming.lock().retain(|_, item| item.client != client);
}
