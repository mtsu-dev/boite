//! What every agent is told beside its task. Boite's own guide can be left out here. A folder of the person's
//! instructions and skills cannot be read yet, and whoever names one is told so.

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::{Db, Tx},
};
use api::brain::{Commands, Config, Configure, Get, Status};

const KEPT: &str = "brain";

pub fn routes(routes: &mut Routes) {
    routes.read::<Commands>(|_, _| Ok(vec![]));
    routes.read::<Get>(|view, _| status(view));
    routes.write::<Configure>(configure);
}

/// Whether an agent is told what Boite is.
pub fn guides(db: &Db) -> Result<bool> {
    Ok(db.document::<Config>(KEPT)?.boite_guide != Some(false))
}

fn status(db: &Db) -> Result<Status> {
    Ok(Status { config: db.document(KEPT)?, entries: [], problems: [], git: None, last_sync: None })
}

fn configure(tx: &mut Tx, wanted: Config) -> Result<Status> {
    if wanted.path.is_some() || wanted.enabled {
        refuse!("This version of Boite reads no folder of instructions and skills yet.");
    }
    let config = Config { boite_guide: wanted.boite_guide.or(tx.document::<Config>(KEPT)?.boite_guide), ..wanted };
    tx.put_document(KEPT, &config)?;
    tx.emit(&config);
    status(tx)
}
