//! The Boite Server app of a phone keeps the releases of this Boite: its controller, a script beside the data folder,
//! finds one, checks it, and puts it in place once this core said that it ends. Both leave each other files in a folder
//! that is made for one update.

use super::{
    VERSION,
    release::{JOURNAL, Release},
};
use crate::{disk::write_private, token};
use anyhow::{Context, Result, bail, ensure};
use api::update::Channel;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs, mem,
    path::{Path, PathBuf},
    process,
    time::{Duration, Instant},
};
use tokio::time::sleep;

/// How long the controller may take for one answer, and to have a release ready.
const LIMIT: Duration = Duration::from_secs(120);
const PATIENCE: Duration = Duration::from_secs(15 * 60);

pub struct Phone {
    root: PathBuf,
    controller: PathBuf,
    /// What it said last of an update that is over.
    said: Mutex<Vec<u8>>,
}

#[derive(Deserialize)]
struct Settings {
    channel: Channel,
}

impl Phone {
    pub fn of(dir: &Path) -> Result<Option<Self>> {
        let folder = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let cli = folder("BOITE_CLI_DIR");
        let beside = cli.as_deref().and_then(Path::parent).filter(|root| root.join("boite-server.ts").exists());
        let Some(root) = folder("BOITE_ANDROID_SERVER_ROOT").or_else(|| beside.map(Into::into)) else {
            return Ok(None);
        };
        let ui = folder("BOITE_UI_DIR").and_then(|ui| host::real(ui).ok());
        let release =
            ui.as_deref().and_then(Path::parent).context("the Boite Server app did not say which release this is")?;
        for (name, is_right) in [
            ("BOITE_DATA_DIR", dir == root.join("data")),
            ("BOITE_CLI_DIR", cli.is_some_and(|cli| cli == root.join("cli"))),
            ("BOITE_UI_DIR", host::real(root.join("current")).is_ok_and(|current| current == release)),
        ] {
            ensure!(is_right, "{name} is not that of the Boite Server app in {}", root.display());
        }
        let mut controllers = [release, &root].map(|folder| folder.join("boite-server.ts")).into_iter();
        let controller = controllers.find(|file| fs::read_to_string(file).is_ok_and(|text| knows_updates(&text)));
        let controller = controller.filter(|_| release.join("managed-update.ts").exists());
        let controller = controller.context(
            "The Boite Server of this phone is too old to be updated from here. Run boite-server update in Termux once",
        )?;
        Ok(Some(Self { root, controller, said: Mutex::default() }))
    }

    /// The app has the choice of the channel.
    pub fn channel(&self) -> Channel {
        let settings = fs::read(self.root.join("config.json")).ok();
        settings
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or(Settings { channel: Channel::Stable })
            .channel
    }

    /// What it says anew of the last update: why that was taken back, or that it was not. It has this core start before
    /// it says so.
    pub fn outcome(&self, dir: &Path) -> Option<Option<String>> {
        let said = fs::read(dir.join("server-update-result.json")).ok()?;
        let outcome = serde_json::from_slice::<Value>(&said).ok()?["error"].as_str().map(Into::into);
        (mem::replace(&mut *self.said.lock(), said.clone()) != said).then_some(outcome)
    }

    async fn ask(&self, args: &[&str]) -> Result<Value> {
        let mut command = tokio::process::Command::new(self.root.join("bin/bun"));
        command.arg(&self.controller).args(args);
        let done = host::run(command, &[], LIMIT).await?;
        let answer: Value = serde_json::from_slice(&done.stdout).unwrap_or_default();
        if done.status.success() && answer["ok"] == true {
            return Ok(answer);
        }
        let said = String::from_utf8_lossy(&done.stderr);
        bail!("the Boite Server app says: {}", answer["error"].as_str().unwrap_or(said.trim()))
    }

    pub async fn newest(&self) -> Result<Option<Release>> {
        let answer = self.ask(&["update", "--check", "--json"]).await?;
        ensure!(answer["managedUpdate"] == 1, "the Boite Server app updates in a way that this Boite does not know");
        ensure!(answer["version"] == **VERSION, "the Boite Server app takes this Boite for {}", answer["version"]);
        let empty = String::new;
        Ok(answer["available"].as_str().filter(|version| *version != *VERSION).map(|version| Release {
            version: version.into(),
            published_at: empty(),
            url: empty(),
            signature: empty(),
            // The controller looks at it.
            journal: JOURNAL,
            keeps_channel: false,
        }))
    }

    /// Comes back once `version` is ready to take the place of this one.
    pub async fn bring(&self, version: &str, dir: &Path) -> Result<Errand> {
        // The controller takes nothing else for the name of an update: 36 letters of a UUID.
        let id = token::hex(token::id::<18>(""));
        let errand = Errand(self.root.join(format!(".boite-update-{id}")), id.clone());
        host::private_folder(&errand.0)?;
        let plan = errand.0.join("plan.json");
        let said = json!({
            "id": id, "root": self.root, "dataDir": dir, "version": version, "previousVersion": *VERSION,
            "channel": self.channel(), "originalPid": process::id(),
        });
        write_private(&plan, &serde_json::to_vec(&said)?)?;
        self.ask(&["managed-update-launch", &plan.to_string_lossy()]).await?;
        let began = Instant::now();
        while !errand.0.join("ready").exists() {
            if let Ok(why) = fs::read_to_string(errand.0.join("error")) {
                bail!(why);
            }
            ensure!(began.elapsed() < PATIENCE, "the Boite Server app did not get it ready");
            sleep(Duration::from_millis(500)).await;
        }
        Ok(errand)
    }
}

/// What a release declares when a core may ask it for an update, whole or as a bundler writes it.
fn knows_updates(controller: &str) -> bool {
    controller.lines().any(|line| {
        let words: Vec<_> = line.split([' ', '=', ';', ',']).filter(|word| !word.is_empty()).collect();
        let words = words.strip_prefix(&["export"]).unwrap_or(&words);
        matches!(words, ["const" | "let" | "var", "MANAGED_UPDATE_PROTOCOL", "1", ..])
    })
}

/// One update that the controller is at. Dropped before this core admits it, it is called off.
pub struct Errand(PathBuf, String);

impl Errand {
    /// This core ends now, and the controller goes on once it did.
    pub fn admit(&self) -> Result<()> {
        Ok(write_private(&self.0.join("admitted"), self.1.as_bytes())?)
    }
}

impl Drop for Errand {
    fn drop(&mut self) {
        if !self.0.join("admitted").exists() {
            // Without the folder it stops too.
            let _ = write_private(&self.0.join("cancelled"), b"");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_says_that_it_knows_updates() {
        for (text, does) in [
            ("import a;\nexport const MANAGED_UPDATE_PROTOCOL = 1;\n", true),
            ("var MANAGED_UPDATE_PROTOCOL = 1, other = 2;", true),
            ("export const MANAGED_UPDATE_PROTOCOL = 2;", false),
            ("// const MANAGED_UPDATE_PROTOCOL = 1;", false),
            ("", false),
        ] {
            assert_eq!(knows_updates(text), does, "{text}");
        }
    }
}
