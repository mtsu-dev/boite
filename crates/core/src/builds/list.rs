//! The machines that lend themselves, as the fleet of this one reads them: a file of its own in a folder where others
//! may keep theirs.

use super::{DOCUMENT, Lenders, has_fleet};
use crate::{
    App,
    disk::write_private,
    error::{Result, log},
    group,
    store::Tx,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const FILE: &str = "boite.json";
/// Which file this core wrote. Another Boite of the same person writes the same one, and a core that never wrote it
/// takes nobody else's away.
const WRITTEN: &str = "builds.file";

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Written {
    path: Option<PathBuf>,
}

fn place() -> Option<PathBuf> {
    let own = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    Some(own.or_else(|| Some(env::home_dir()?.join(".config")))?.join("fleet.d").join(FILE))
}

/// The words that lead the fleet to a machine. It adds one of its own, which says nothing here.
fn via(app: &App, id: &str) -> Vec<String> {
    let mut words = vec![app.program.to_string_lossy().into_owned()];
    if app.program.file_stem().is_some_and(|name| name == "boite-core") {
        words.push("cli".into());
    }
    words.extend(["builds", "link", id, "--data-dir"].map(str::to_string));
    words.push(app.dir.to_string_lossy().into_owned());
    words
}

/// Writes the list as it is now, if it is not there yet, or takes it away when nobody is on it.
pub fn write(tx: &mut Tx) -> Result<()> {
    let app = tx.app;
    let said: Lenders = tx.document(DOCUMENT)?;
    let lends = |id: &str| said.get(id).is_some_and(|said| said.lends && said.able);
    let members = group::others(tx, app)?;
    let lenders: Vec<_> = members.iter().filter(|member| lends(&member.card.core_id)).collect();
    let written: Written = tx.document(WRITTEN)?;
    if lenders.is_empty() || !has_fleet() {
        let Some(path) = written.path else { return Ok(()) };
        tx.put_document(WRITTEN, &Written::default())?;
        tx.then(move |_| match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => log!("builds: {}: {error}", path.display()),
            _ => {}
        });
        return Ok(());
    }
    let Some(path) = place() else { return Ok(()) };
    // Two machines may have one name, and the fleet knows a box by it.
    let name = |at: usize| {
        let own = &lenders[at].card.name;
        let before = lenders[..at].iter().filter(|other| other.card.name == *own).count();
        if before == 0 { own.clone() } else { format!("{own} {}", before + 1) }
    };
    let boxes = lenders.iter().enumerate();
    let boxes: Vec<_> =
        boxes.map(|(at, member)| json!({ "name": name(at), "via": via(app, &member.card.core_id) })).collect();
    let text = serde_json::to_vec_pretty(&json!({ "boxes": boxes }))?;
    if written.path.as_ref() != Some(&path) {
        tx.put_document(WRITTEN, &Written { path: Some(path.clone()) })?;
    }
    tx.then(move |_| {
        if fs::read(&path).is_ok_and(|now| now == text) {
            return;
        }
        let folder = path.parent().unwrap_or(Path::new("/"));
        let written = fs::create_dir_all(folder).and_then(|()| write_private(&path, &text));
        written.unwrap_or_else(|error| log!("builds: {}: {error}", path.display()));
    });
    Ok(())
}
