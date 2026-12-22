//! What is remembered beside the rows of a mochi: one document for each conversation, routine or mochi, `<name>/<id>`.

use crate::{
    error::Result,
    store::{Db, Tx},
};
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Display;

pub trait Kept: Default + Serialize + DeserializeOwned {
    const NAME: &'static str;

    fn of(db: &Db, id: impl Display) -> Result<Self> {
        db.document(&format!("{}/{id}", Self::NAME))
    }

    fn put(&self, tx: &mut Tx, id: impl Display) -> Result<()> {
        tx.put_document(&format!("{}/{id}", Self::NAME), self)
    }

    fn forget(tx: &mut Tx, id: impl Display) -> Result<()> {
        tx.execute("DELETE FROM documents WHERE id = ?1", [format!("{}/{id}", Self::NAME)]).map(drop)
    }
}
