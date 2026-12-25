//! The machines that lend themselves, as the fleet of this one reads them: a file of its own in a folder where others
//! may keep theirs. There is none while this machine does not take part.

use super::{DOCUMENT, Lenders, shares};
use crate::{
    App,
    disk::write_private,
    error::{Result, log},
    group, server,
    store::Tx,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env, fs, io,
    iter::once,
    path::{Path, PathBuf},
};

/// Which file this core wrote: it takes nobody else's away.
const WRITTEN: &str = "builds.file";

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Written {
    path: Option<PathBuf>,
}

/// Another Boite of the same person has a file of its own beside this one.
fn place(app: &App) -> Option<PathBuf> {
    let file = format!("boite-{}.json", &app.keys.id[..8]);
    let own = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    Some(own.or_else(|| Some(env::home_dir()?.join(".config")))?.join("fleet.d").join(file))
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

/// What the fleet calls each machine. It knows a box by its name, and one that is called as this machine is for itself.
fn names(own: String, machines: &[&str]) -> Vec<String> {
    let mut taken = vec![own];
    for name in machines {
        let others = (2..).map(|nth| format!("{name} {nth}")).filter(|other| !machines.contains(&&**other));
        taken.extend(once(name.to_string()).chain(others).find(|name| !taken.contains(name)));
    }
    taken.split_off(1)
}

/// Writes the list as it is now, if it is not there yet, or takes it away when nobody is on it. A fleet may come later.
pub fn write(tx: &mut Tx) -> Result<()> {
    let app = tx.app;
    let said: Lenders = tx.document(DOCUMENT)?;
    let mut lenders = if shares(tx)? { group::others(tx, app)? } else { vec![] };
    lenders.retain(|member| said.get(&member.card.core_id).is_some_and(|said| said.lends && said.able));
    let path = place(app).filter(|_| !lenders.is_empty());
    let written: Written = tx.document(WRITTEN)?;
    if written.path != path {
        tx.put_document(WRITTEN, &Written { path: path.clone() })?;
    }
    if let Some(old) = written.path.filter(|old| Some(old) != path.as_ref()) {
        tx.then(move |_| match fs::remove_file(&old) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => log!("builds: {}: {error}", old.display()),
            _ => {}
        });
    }
    let Some(path) = path else { return Ok(()) };
    let names = names(server::hostname(), &lenders.iter().map(|member| &*member.card.name).collect::<Vec<_>>());
    let boxes = names.iter().zip(&lenders);
    let boxes: Vec<_> =
        boxes.map(|(name, member)| json!({ "name": name, "via": via(app, &member.card.core_id) })).collect();
    let text = serde_json::to_vec_pretty(&json!({ "boxes": boxes }))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_machine_has_a_name_that_no_other_has() {
        let names = |machines: &[&str]| names("desk".into(), machines);
        assert_eq!(names(&["mac", "tower"]), ["mac", "tower"]);
        assert_eq!(names(&["mac", "mac", "mac 2", "mac"]), ["mac", "mac 3", "mac 2", "mac 4"]);
        assert_eq!(names(&["desk 2", "desk"]), ["desk 2", "desk 3"]);
    }
}
