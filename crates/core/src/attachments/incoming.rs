//! Files that come in pieces. One is written as it comes, out of sight, and leaves with the client that was sending it.

use super::{
    holds::discard,
    in_background,
    keep::{keep, new_id},
    limits,
};
use crate::{
    App, contacts,
    error::{Error, Result, refuse},
    hub::ClientId,
    router::Ctx,
    token,
};
use api::{
    ById, DONE, Done,
    attachments::{AppendParams, Appended, BeginParams, MOST, PIECE, Sent},
    messages::{Attachment, Kind},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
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
    /// A piece of it is on its way to the disk.
    is_written: bool,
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

pub async fn begin(ctx: Ctx, asked: BeginParams) -> Result<Sent> {
    let BeginParams { name, mime_type, bytes, thread_id } = asked;
    thread_id.map_or(Ok(()), |thread| contacts::refuse_pieces(ctx.app, thread))?;
    if name.is_empty() || bytes == 0 {
        return Err(Error::Invalid("attachments.begin: expected a file name and a size above 0".into()));
    }
    let file = Attachment { kind: Kind::File, mime_type, data: String::new(), name: Some(name) };
    limits::check(std::slice::from_ref(&file))?;
    let id = new_id();
    let draft = draft(ctx.app)?.with_file_name(&id);
    let room = host::room(&ctx.app.dir).map(|(free, _)| free.saturating_sub(SPARE));
    let mut incoming = ctx.app.incoming.lock();
    // Those on their way have yet to take the room they need.
    let coming = incoming.values().map(|other| other.bytes - other.received).sum::<u64>();
    if room.is_some_and(|room| room.saturating_sub(coming) < bytes) {
        let name = limits::label(&file, 0);
        refuse!({ "says": "file-room", "name": name }, "{name}: not enough free space on this machine");
    }
    if incoming.values().filter(|other| other.client == ctx.client && other.is_due()).count() >= MOST {
        refuse!({ "says": "uploads-full" }, "Cannot start another upload now.");
    }
    File::create_new(&draft)?;
    let item = Incoming { client: ctx.client, file, bytes, received: 0, is_written: false, draft };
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

/// What a piece had to be. It made sense, but not now or not from here: the form it came from has nothing to mend.
fn not_so(field: &str, expected: String) -> Error {
    Error::Because(format!("{field}: expected {expected}"), json!({ "field": field, "expected": expected }))
}

fn not_here() -> Error {
    not_so("id", "an active upload on this connection".into())
}

pub async fn append(ctx: Ctx, asked: AppendParams) -> Result<Appended> {
    in_background(move || {
        let AppendParams { id, offset, data } = asked;
        let (file, draft, left) = {
            let mut incoming = ctx.app.incoming.lock();
            let item = incoming.get_mut(&id).filter(|item| item.client == ctx.client && item.is_due());
            let item = item.ok_or_else(not_here)?;
            if item.is_written || item.received != offset {
                return Err(not_so("offset", format!("{} and no pending write", item.received)));
            }
            item.is_written = true;
            (item.file.clone(), item.draft.clone(), item.bytes - offset)
        };
        let written = write(ctx.app, &id, &file, &draft, &data, left);
        let mut incoming = ctx.app.incoming.lock();
        let Some(mut item) = incoming.remove(&id) else {
            drop(incoming);
            // Its client took it back meanwhile, or left.
            if let Ok((_, Some(_))) = written {
                ctx.app.write(|tx| discard(tx, id))?;
            }
            return Err(not_here());
        };
        // Whatever failed, the file is gone.
        let (more, file) = written?;
        (item.received, item.is_written) = (offset + more, false);
        let offset = item.received;
        wait(ctx, &mut incoming, id, item);
        Ok(Appended { offset, file })
    })
    .await
}

/// Adds a piece to what is there of a file, and says how long it was. The last one makes it a file that can be named.
fn write(
    app: &'static App,
    id: &str,
    file: &Attachment,
    draft: &Path,
    data: &str,
    left: u64,
) -> Result<(u64, Option<Attachment>)> {
    let piece = BASE64_STANDARD.decode(data).ok().filter(|piece| (1..=PIECE).contains(&piece.len()));
    let Some(piece) = piece.filter(|piece| piece.len() as u64 <= left) else {
        return Err(not_so("data", "a nonempty base64 chunk within the remaining size and 1 MiB".into()));
    };
    match File::options().append(true).open(draft).and_then(|mut draft| draft.write_all(&piece)) {
        Err(error) if error.kind() == io::ErrorKind::StorageFull => {
            let name = limits::label(file, 0);
            refuse!({ "says": "file-room", "name": name }, "{name}: not enough free space on this machine")
        }
        written => written?,
    }
    let more = piece.len() as u64;
    if more < left {
        return Ok((more, None));
    }
    let name = file.name.as_deref().unwrap_or_default();
    let data = keep(app, draft, id.into(), name, &file.mime_type)?.name();
    Ok((more, Some(Attachment { data, ..file.clone() })))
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
