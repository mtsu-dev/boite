//! Files that come in pieces. One is written as it comes, out of sight, and leaves with the client that was sending it.

use super::{in_background, keep::keep, limits};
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
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};

/// What is left free for everything else on the disk.
const SPARE: u64 = 64 << 20;

/// A file of which a part is there.
pub struct Incoming {
    client: ClientId,
    /// What it will be. It has no bytes here.
    file: Attachment,
    bytes: u64,
    received: u64,
    draft: PathBuf,
    hash: Sha256,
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
    if host::room(&ctx.app.dir).is_some_and(|room| room < bytes.saturating_add(SPARE)) {
        refuse!("{}: not enough free space on this machine", limits::label(&file, 0));
    }
    let draft = draft(ctx.app)?;
    let id = draft.file_name().unwrap_or_default().to_string_lossy().into_owned();
    File::create_new(&draft)?;
    let item = Incoming { client: ctx.client, file, bytes, received: 0, draft, hash: Sha256::new() };
    let mut incoming = ctx.app.incoming.lock();
    if incoming.values().filter(|other| other.client == ctx.client).count() >= MOST {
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

pub async fn append(ctx: Ctx, asked: AppendParams) -> Result<Appended> {
    in_background(move || {
        let AppendParams { id, offset, data } = asked;
        let piece = BASE64_STANDARD.decode(data).ok().filter(|piece| (1..=PIECE).contains(&piece.len()));
        let mut item = {
            let mut incoming = ctx.app.incoming.lock();
            let due = incoming.get(&id).filter(|item| item.client == ctx.client).map(|item| item.received);
            match due {
                None => refuse!("id: expected an active upload on this connection"),
                Some(due) if due != offset => refuse!("offset: expected {due} and no pending write"),
                // Whatever fails from here on, the file is gone.
                Some(_) => incoming.remove(&id).expect("it was there"),
            }
        };
        let Some(piece) = piece.filter(|piece| piece.len() as u64 <= item.bytes - offset) else {
            refuse!("data: expected a nonempty base64 chunk within the remaining size and 1 MiB");
        };
        match File::options().append(true).open(&item.draft).and_then(|mut draft| draft.write_all(&piece)) {
            Err(error) if error.kind() == io::ErrorKind::StorageFull => {
                refuse!("{}: not enough free space on this machine", limits::label(&item.file, 0))
            }
            written => written?,
        }
        item.hash.update(&piece);
        item.received += piece.len() as u64;
        let offset = item.received;
        if offset < item.bytes {
            wait(ctx, &mut ctx.app.incoming.lock(), id, item);
            return Ok(Appended { offset, file: None });
        }
        let name = item.file.name.as_deref().unwrap_or_default();
        let data = keep(ctx.app, &item.draft, item.hash.clone().finalize().into(), name, &item.file.mime_type)?.name();
        Ok(Appended { offset, file: Some(Attachment { data, ..item.file.clone() }) })
    })
    .await
}

/// One that is complete stays a while, as any that no prompt names.
pub async fn cancel(ctx: Ctx, ById { id }: ById) -> Result<Done> {
    let mut incoming = ctx.app.incoming.lock();
    if incoming.get(&id).is_some_and(|item| item.client != ctx.client) {
        refuse!("id: expected an active upload on this connection");
    }
    incoming.remove(&id);
    Ok(DONE)
}

/// A client left, and what it was sending with it.
pub fn forget(app: &App, client: ClientId) {
    app.incoming.lock().retain(|_, item| item.client != client);
}
