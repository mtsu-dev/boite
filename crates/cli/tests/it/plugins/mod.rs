//! Plugins: what they add, what they reach, and where they come from.

mod adds;
pub mod gateway;
pub mod installs;
mod pages;
mod programs;

use crate::{
    commands::boite,
    core::{Core, Folder, git, script, write},
};
use api::{Empty, plugins};
use client::{Client, Events};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A program that says who runs it and how, then what `$SAYS` holds.
const TELLER: &str = "\
echo \"args $*\"
echo \"in $(pwd -W 2>/dev/null || pwd) for ${BOITE_CALLER_THREAD_ID:-nobody}\"
echo \"$BOITE_PLUGIN_ID keeps $BOITE_PLUGIN_DATA\"
echo \"agent ${BOITE_AGENT_TOKEN:-none}\"
echo \"token $BOITE_TOKEN\"
echo 'to stderr' >&2
[ \"$2\" = --fail ] && exit 3
exit 0
";

/// What every manifest has. The rest is `more`.
fn manifest(id: &str, more: Value) -> Value {
    let mut manifest = json!({
        "schema": 2, "id": id, "name": id.to_uppercase(), "version": "1.0.0", "description": "Says hello.",
        "homepage": "https://example.com/hello",
    });
    for (name, value) in more.as_object().unwrap() {
        manifest[name] = value.clone();
    }
    manifest
}

fn command(name: &str) -> Value {
    json!([{ "name": name, "description": "Lists recent threads.", "usage": "[--json]" }])
}

/// The folder where the author of a plugin writes it. Its program is `<id>.js`, for the Bun of these tests.
fn written(folder: &Folder, id: &str, more: Value) -> PathBuf {
    let place = folder.path().join("written").join(id);
    fs::create_dir_all(&place).unwrap();
    write(&place, "boite-plugin.json", manifest(id, more).to_string());
    write(&place, &format!("{id}.js"), TELLER);
    place
}

/// A Bun whose scripts are those of a shell.
fn bun_at(place: &Path) -> String {
    let skip = "while case \"$1\" in --preload) shift;; -*) ;; *) false;; esac; do shift; done\nexec sh \"$@\"\n";
    script(place, skip).to_str().unwrap().into()
}

pub fn bun(folder: &Folder) -> (&'static str, String) {
    ("BOITE_BUN", bun_at(&folder.path().join("bun")))
}

/// As one that an agent started, whose token is not for a plugin.
async fn start(folder: &Folder) -> Core {
    let git = folder.path().join("git").to_str().unwrap().into();
    let env = [bun(folder), ("BOITE_GIT", git), ("BOITE_AGENT_TOKEN", "that of an agent".into())];
    Core::start_with(folder, env).await
}

/// A repository at `https://example.com/<path>`.
fn published(folder: &Folder, path: &str, files: &[(&str, &str)]) -> PathBuf {
    let place = folder.path().join("git/example.com").join(path);
    fs::create_dir_all(&place).unwrap();
    if !place.join(".git").exists() {
        git(&place, &["init", "-q", "-b", "main"]);
    }
    for (name, text) in files {
        write(&place, name, text);
    }
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "a version"]);
    place
}

pub async fn row(core: &Core, id: &str) -> Option<Value> {
    let all = core.call::<plugins::List>(Empty {}).await;
    all.iter().find(|plugin| plugin.id == id).map(|plugin| serde_json::to_value(plugin).unwrap())
}

/// Speaks to the core as a program of a plugin does.
pub async fn as_plugin(core: &Core, token: &str) -> Result<(Client, Events), String> {
    let joined = Client::connect(&core.url, token, "plugin").await.map_err(|error| format!("{error:#}"))?;
    Ok((joined.0, joined.2))
}

/// One that answers in place of its person, in a core that has its [bun].
pub async fn answerer(folder: &Folder, core: &Core) -> (Client, Events) {
    let more = json!({
        "runtime": "bun", "executable": "nod", "permissions": ["questions.write"],
        "provides": { "commands": command("nod-on") },
    });
    let place = written(folder, "nod", more);
    core.ask::<plugins::Dev>(json!({ "path": place })).await;
    as_plugin(core, &token(&boite(folder, &["nod-on"]).unwrap())).await.unwrap()
}

/// The token that the program printed.
fn token(said: &str) -> String {
    let line = said.lines().find_map(|line| line.strip_prefix("token "));
    line.expect("it prints its token").into()
}
