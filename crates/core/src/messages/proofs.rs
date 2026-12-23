//! A conversation that a client holds already: it is told what changed since, or that nothing did.
//!
//! The client shows a hash of what it was given. It covers what the copies leave out as well, so a card that changed
//! under its fold is sent again.

use super::pages::{At, Found, Reader, Size, is_open};
use crate::{error::Result, store::Db};
use api::{
    MessageId,
    rules::{ProofHash, SomeId, Whole},
    threads::{Prefix, Proof, Sync},
};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};

pub struct Opened {
    pub found: Found,
    /// The first of what is found, when it goes on from what the client holds.
    pub from: Option<MessageId>,
    pub proof: Option<Proof>,
    /// The client holds all of it.
    pub is_known: bool,
}

type Hashes = Vec<(MessageId, [u8; 32])>;

/// What was said from `after` on, if the client holds the rest, or else the page it would have asked for.
pub fn open(reader: &Reader, at: At, size: Size, after: Option<&SomeId>, sync: Option<&Sync>) -> Result<Opened> {
    let known = sync.and_then(|sync| if let Sync::Held(proof) = sync { Some(proof) } else { None });
    let most = size.messages.unwrap_or(super::pages::PAGE).clamp(1, super::pages::MOST);
    let tail = after.map_or(Ok(None), |after| resume(reader, after, known, most))?;
    let (found, from, held) = match tail {
        Some((found, from, held)) => (found, Some(from), held),
        None => (reader.page(at, size)?, None, Some(vec![])),
    };
    if sync.is_none() || found.rows.is_empty() {
        return Ok(Opened { found, from, proof: None, is_known: false });
    }
    let hashes = found.rows.iter().map(|row| Ok((row.head.id, reader.digest(row)?))).collect::<Result<Hashes>>()?;
    let changes = |row: &super::pages::Row| is_open(&row.head) || !found.is_over(row.head.turn_id);
    let anchor = found.rows.iter().position(changes).unwrap_or(found.rows.len() - 1);
    let before = held.map(|held| [&held[..], &hashes[..anchor]].concat()).filter(|before| before.len() <= 200);
    let from_there = found.rows[anchor].head.id;
    let prefix = before.map(|before| Prefix {
        first: named(before.first().map_or(from_there, |(id, _)| *id)),
        count: Whole(before.len() as u32),
        hash: hash(reader, &before),
    });
    let proof = Proof { from: named(from_there), hash: hash(reader, &hashes[anchor..]), prefix };
    let is_known = from.is_some() && known.is_some_and(|known| known.hash == hash(reader, &hashes));
    Ok(Opened { found, from, proof: Some(proof), is_known })
}

/// All from a message on, with the hashes of what the client holds before it. Nothing when that is not what it shows,
/// or when there is too much.
#[allow(clippy::type_complexity, reason = "its three parts are taken apart at once")]
fn resume(
    reader: &Reader,
    after: &SomeId,
    known: Option<&Proof>,
    most: usize,
) -> Result<Option<(Found, MessageId, Option<Hashes>)>> {
    let Some((seq, id)) = place(reader.db, reader, after)? else { return Ok(None) };
    let mut held = None;
    if let Some(Proof { from, prefix: Some(prefix), .. }) = known {
        let before = reader.digests(seq, prefix.count.0 as usize)?;
        let first = before.first().map_or(id, |(id, _)| *id);
        let same = before.len() == prefix.count.0 as usize && named(first) == prefix.first;
        if !same || from != after || hash(reader, &before) != prefix.hash {
            return Ok(None);
        }
        held = Some(before);
    }
    Ok(reader.tail(seq, most)?.map(|found| (found, id, held)))
}

fn place(db: &Db, reader: &Reader, id: &SomeId) -> Result<Option<(i64, MessageId)>> {
    let sql = "SELECT seq, id FROM messages WHERE id = ?1 AND thread = ?2";
    Ok(db.all(sql, (&id.0, reader.thread), |row| Ok((row.get(0)?, row.get(1)?)))?.pop())
}

fn named(id: MessageId) -> SomeId {
    SomeId(id.to_string())
}

/// Of messages as one reader gets them: with other cards folded it does not hold the same.
fn hash(reader: &Reader, messages: &[(MessageId, [u8; 32])]) -> ProofHash {
    let mut all = Sha256::new();
    all.update(format!("{:?}", reader.light));
    messages.iter().for_each(|(_, one)| all.update(one));
    ProofHash(BASE64_URL_SAFE_NO_PAD.encode(all.finalize()))
}
