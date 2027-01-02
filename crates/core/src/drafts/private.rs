//! What a person wants no trace of: it is written in memory only, for the connection it came from, and leaves with it.
//!
//! The tables are those of `store/private.sql`. A change of them is part of the change around it, like any other.

use super::{name, named};
use crate::{
    App, attachments,
    error::{Error, Result, log, refuse},
    hub::ClientId,
    router::Ctx,
    store::Tx,
    token,
};
use api::{
    ThreadId,
    composer::{Key, Named, Record, Section, Value},
    messages::Attachment,
    threads::Thread,
};
use std::time::Duration;

/// How the id of such a file begins, which the clients look for.
const FILE: &str = "private-";
/// How long a file waits for the box that will name it, and how much may wait for one connection and for all.
const KEPT: Duration = Duration::from_secs(15 * 60);
const MOST: i64 = 64 << 20;
const MOST_OF_ALL: i64 = 128 << 20;

/// Whose a box is, if it is one of these.
pub fn owner(tx: &Tx, key: &Key) -> Result<Option<ClientId>> {
    let owner = tx.one::<i64>("SELECT client FROM private WHERE id = ?1", [name(key)])?;
    Ok(owner.map(|client| client as ClientId))
}

pub fn refuse_foreign(tx: &Tx, key: &Key) -> Result<()> {
    match owner(tx, key)? {
        Some(owner) if tx.client != Some(owner) => {
            Err(Error::NotFound("composer.id: this private composer belongs to another connection".into()))
        }
        _ => Ok(()),
    }
}

/// Whether what is about to be written is for nobody else to see.
pub fn is_wanted(tx: &Tx, key: &Key, value: &Value) -> Result<bool> {
    let begun = |start: &serde_json::Value| start["incognito"] == true;
    let mut requests = value.input.queued.iter().filter_map(|item| item.request.as_ref()?.more.get("start"));
    Ok(value.draft.as_ref().is_some_and(|draft| draft.incognito == Some(true))
        || requests.any(begun)
        || key.section == Section::Inputs && is_incognito(tx, &key.id)?)
}

fn is_incognito(tx: &Tx, thread: &str) -> Result<bool> {
    let Ok(thread) = thread.parse::<ThreadId>() else { return Ok(false) };
    Ok(tx.find::<Thread>(thread)?.is_some_and(|thread| thread.incognito))
}

/// The records a client may read, the private ones of others left out, after the one of this name.
pub fn records(tx: &Tx, from: &str) -> Result<Vec<String>> {
    let all = "SELECT data FROM (SELECT id, data FROM drafts UNION ALL SELECT id, data FROM private WHERE client = ?2)
               WHERE id > ?1 AND replace(id, 'inputs/', '') NOT IN (SELECT value FROM json_each(?3)) ORDER BY id";
    let hidden = serde_json::to_string(&tx.app.hub.lock().live().hidden(tx.caller))?;
    tx.all(all, (from, tx.client.map(|client| client as i64), hidden), |row| row.get(0))
}

/// Writes a record in memory, for the client that has it already or the one that asks.
pub fn write(tx: &mut Tx, record: &Record) -> Result<()> {
    let client = owner(tx, &record.key)?.or(tx.client).unwrap_or_default();
    let sql = "INSERT INTO private (id, client, data) VALUES (?1, ?2, ?3) ON CONFLICT (id) DO UPDATE SET data = ?3";
    tx.execute(sql, (name(&record.key), client as i64, serde_json::to_string(record)?))?;
    settle(tx, client)
}

/// What becomes of a box is as private as the box, and for the same client.
pub fn give(tx: &mut Tx, from: &Key, to: Record) -> Result<Record> {
    let Some(client) = owner(tx, from)? else { return Ok(to) };
    let to = Record { private_mode: Some(true), ..to };
    let sql = "INSERT INTO private (id, client, data) VALUES (?1, ?2, ?3)";
    tx.execute(sql, (name(&to.key), client as i64, serde_json::to_string(&to)?))?;
    Ok(to)
}

/// Keeps the files the boxes of a client name, and drops those they named until now.
fn settle(tx: &mut Tx, client: ClientId) -> Result<()> {
    let boxes: Vec<String> = tx.all("SELECT data FROM private WHERE client = ?1", [client as i64], |row| row.get(0))?;
    let boxes = boxes.iter().map(|text| serde_json::from_str::<Record>(text)).collect::<Result<Vec<_>, _>>()?;
    let files = boxes.iter().filter_map(|record| record.value.as_ref()).flat_map(named).flatten();
    let files = serde_json::to_string(&files.map(|file| &file.asset_id).collect::<Vec<_>>())?;
    let left = "DELETE FROM private_files WHERE client = ?1 AND until IS NULL
                AND id NOT IN (SELECT value FROM json_each(?2))";
    tx.execute(left, (client as i64, &files))?;
    let taken = "UPDATE private_files SET until = NULL WHERE client = ?1 AND id IN (SELECT value FROM json_each(?2))";
    tx.execute(taken, (client as i64, &files)).map(drop)
}

/// Keeps a file for the box that will name it. A client that sends it again gets the same id.
pub fn receive(ctx: Ctx, file: &Attachment) -> Result<String> {
    attachments::check(std::slice::from_ref(file))?;
    let data = serde_json::to_string(file)?;
    let id = [FILE, &token::hash(format!("{} {data}", ctx.client))[..32]].concat();
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // One that left meanwhile would leave it here for good.
        if !tx.app.hub.lock().knows(ctx.client) {
            refuse!({ "says": "draft-private-over" }, "The connection of this private composer is over.");
        }
        tx.execute("DELETE FROM private_files WHERE until <= ?1", [tx.now])?;
        if tx.one::<i64>("SELECT 1 FROM private_files WHERE id = ?1", [&id])?.is_some() {
            let again = "UPDATE private_files SET until = ?2 WHERE id = ?1 AND until IS NOT NULL";
            return tx.execute(again, (&id, tx.now + KEPT));
        }
        let (client, bytes) = (ctx.client as i64, data.len() as i64);
        let waiting = "SELECT coalesce(sum(bytes), 0), coalesce(sum(bytes) FILTER (WHERE client = ?1), 0)
                       FROM private_files WHERE until IS NOT NULL";
        let sums = tx.all(waiting, [client], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        if sums.iter().any(|(all, own)| all + bytes > MOST_OF_ALL || own + bytes > MOST) {
            refuse!(
                "composer.asset.put: pending incognito attachments exceed the byte budget; save the draft before \
                 uploading more"
            );
        }
        let sql = "INSERT INTO private_files (id, client, data, bytes, until) VALUES (?1, ?2, ?3, ?4, ?5)";
        tx.execute(sql, (&id, client, &data, bytes, tx.now + KEPT))
    })?;
    Ok(id)
}

pub fn is_file(id: &str) -> bool {
    id.starts_with(FILE)
}

/// A file a box names, whole. Its box says what it is called.
pub fn file(tx: &Tx, Named { kind, mime_type, name, asset_id }: &Named) -> Result<Attachment> {
    let Some(text) = tx.one::<String>("SELECT data FROM private_files WHERE id = ?1", [asset_id])? else {
        return Err(Error::NotFound(
            "composer.assetId: expected an uploaded attachment of this connection. Attach it again.".into(),
        ));
    };
    let Attachment { data, .. } = serde_json::from_str(&text)?;
    Ok(Attachment { kind: *kind, mime_type: mime_type.clone(), data, name: name.clone() })
}

/// Refuses a file of another client, and one that only a private box may name.
pub fn check_file(tx: &Tx, record: &Record, id: &str) -> Result<()> {
    if record.private_mode.is_none() {
        let public = "composer.assetId: a memory-only attachment requires an incognito record";
        return Err(Error::Invalid(public.into()));
    }
    let client = tx.one::<i64>("SELECT client FROM private_files WHERE id = ?1", [id])?;
    if client.is_none() || client != tx.client.map(|client| client as i64) {
        let missing = "composer.assetId: expected an uploaded attachment of this connection. Attach it again.";
        return Err(Error::NotFound(missing.into()));
    }
    Ok(())
}

/// The private record of a client that names this file.
pub fn holder(tx: &Tx, id: &str) -> Result<Option<Record>> {
    for text in records(tx, "")?.iter().filter(|text| text.contains(id)) {
        let record = serde_json::from_str::<Record>(text)?;
        if record.private_mode.is_some() && record.value.iter().flat_map(named).flatten().any(|it| it.asset_id == id) {
            return Ok(Some(record));
        }
    }
    Ok(None)
}

/// A client left, and all this with it.
pub fn forget(app: &'static App, client: ClientId) {
    // With this core its memory ends too, and all this with it.
    if app.ending.borrow().is_some() {
        return;
    }
    let client = client as i64;
    let forgotten = app.write(|tx| {
        let any = "SELECT 1 FROM private WHERE client = ?1 UNION ALL SELECT 1 FROM private_files WHERE client = ?1";
        if tx.one::<i64>(any, [client])?.is_some() {
            tx.execute("DELETE FROM private WHERE client = ?1", [client])?;
            tx.execute("DELETE FROM private_files WHERE client = ?1", [client])?;
        }
        Ok(())
    });
    if let Err(error) = forgotten {
        log!("private drafts: {error:?}");
    }
}
