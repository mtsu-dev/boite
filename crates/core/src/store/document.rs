//! What is remembered beside the rows: a JSON document for each conversation, project or other, `<name>/<id>`.

use super::{Db, Tx};
use crate::error::Result;
use rusqlite::types::FromSql;
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Display;

/// `Trouble::of(db, thread)` reads one, and `trouble.put(tx, thread)` writes it. One that was never written is the
/// default.
pub trait Document: Default + Serialize + DeserializeOwned {
    const NAME: &'static str;
    /// What each of them is about. Those of a conversation are erased with it.
    type Id: Display;

    fn of(db: &Db, id: Self::Id) -> Result<Self> {
        db.document(&name::<Self>(&id))
    }

    fn put(&self, tx: &mut Tx, id: Self::Id) -> Result<()> {
        tx.put_document(&name::<Self>(&id), self)
    }

    fn forget(tx: &mut Tx, id: Self::Id) -> Result<()> {
        tx.execute("DELETE FROM documents WHERE id = ?1", [name::<Self>(&id)]).map(drop)
    }

    fn is_there(db: &Db, id: Self::Id) -> Result<bool> {
        Ok(db.one::<i64>("SELECT 1 FROM documents WHERE id = ?1", [name::<Self>(&id)])?.is_some())
    }

    /// All those that have one.
    fn ids(db: &Db) -> Result<Vec<Self::Id>>
    where
        Self::Id: FromSql,
    {
        let start = name::<Self>(&"");
        db.all(&format!("SELECT substr(id, {}) FROM documents WHERE id GLOB '{start}*'", start.len() + 1), [], |row| {
            row.get(0)
        })
    }
}

fn name<D: Document>(id: &dyn Display) -> String {
    format!("{}/{id}", D::NAME)
}
