//! Where the ChatGPT app keeps Codex Computer Use on a Mac.

use crate::{
    command::{Finished, command},
    computer::{Found, Parts},
    os::real,
};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

const CHATGPT: &str = "/Applications/ChatGPT.app";
/// The newer place first.
const CODEX: [&str; 2] = ["Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex", "Contents/Resources/codex"];
const APP: &str = "Codex Computer Use.app";
const CLIENT: &str = "Contents/SharedSupport/SkyComputerUseClient.app/Contents/MacOS/SkyComputerUseClient";
/// Where it was once, in ChatGPT itself.
const BEFORE: &str = "Contents/Resources/plugins/openai-bundled/plugins/computer-use";
/// What Apple calls OpenAI.
const TEAM: &str = "2DC432GLL2";

/// How long a question to one of these programs takes at most.
const LIMIT: Duration = Duration::from_secs(20);

/// The places of this machine, and the home folder in a test.
struct Places {
    chatgpt: PathBuf,
    home: PathBuf,
}

impl Places {
    fn here() -> Self {
        Self { chatgpt: CHATGPT.into(), home: env::home_dir().unwrap_or_default() }
    }

    fn codex(&self) -> [PathBuf; 2] {
        CODEX.map(|path| self.chatgpt.join(path))
    }

    /// Where the app may be, the usual place first.
    fn apps(&self) -> [PathBuf; 2] {
        let home = real(&self.home).unwrap_or_else(|_| self.home.clone());
        [home.join(".codex/computer-use").join(APP), self.chatgpt.join(BEFORE).join(APP)]
    }

    /// What is there, whoever made it.
    fn look(&self) -> Result<Parts, String> {
        let codex = self.codex();
        let Some(found) = codex.iter().find(|path| path.exists()) else {
            return Err(format!("the ChatGPT desktop app is not installed (no {})", codex[0].display()));
        };
        let codex = real(found).map_err(|_| format!("{} could not be resolved", found.display()))?;
        if !codex.starts_with(&self.chatgpt) {
            return Err(format!("{} leads out of ChatGPT.app, to {}", found.display(), codex.display()));
        }
        let [usual, before] = self.apps();
        let is_usual = usual.join(CLIENT).exists();
        let app = if is_usual { usual } else { before };
        let client = app.join(CLIENT);
        if !client.exists() {
            let off = "Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)";
            return Err(off.into());
        }
        if [&app, &client].iter().any(|path| real(path).ok().as_ref() != Some(path)) {
            let link = "is reached through a link, which Boite does not follow for Codex Computer Use";
            return Err(format!("{} {link}", client.display()));
        }
        let home = app.ancestors().nth(2).filter(|_| is_usual).map(Path::to_path_buf);
        Ok(Parts::Macos { codex, app, client, home })
    }
}

/// The files that change when it is installed, turned on or removed.
pub fn watched() -> Vec<PathBuf> {
    let places = Places::here();
    places.codex().into_iter().chain(places.apps().map(|app| app.join(CLIENT))).collect()
}

pub async fn find() -> Result<Found, String> {
    let parts = Places::here().look()?;
    let Parts::Macos { codex, app, client, .. } = &parts else { unreachable!("this is a Mac") };
    signed(codex, TEAM).await?;
    signed(client, TEAM).await?;
    let version = ask(&codex.to_string_lossy(), &["--version"]).await?;
    let number = version.stdout.trim().strip_prefix("codex-cli ").filter(|_| version.ok).map(str::trim);
    let Some(number) = number.filter(|number| number.starts_with(|first: char| first.is_ascii_digit())) else {
        return Err("the version of the ChatGPT app's codex could not be read".into());
    };
    let about = app.join("Contents/Info.plist").to_string_lossy().into_owned();
    let build = ask("/usr/bin/plutil", &["-extract", "CFBundleVersion", "raw", &about]).await?;
    let its = build.stdout.trim();
    if !build.ok || its.is_empty() {
        return Err("the build of Codex Computer Use could not be read".into());
    }
    Ok(Found { version: format!("codex-cli {number}, Computer Use {its}"), parts })
}

async fn ask(program: &str, words: &[&str]) -> Result<Finished, String> {
    command(Path::new("/"), program, words, LIMIT).await.map_err(|error| format!("{error:#}"))
}

/// Whether the team with this name made a file, and nobody changed it since.
async fn signed(path: &Path, team: &str) -> Result<(), String> {
    const CODESIGN: &str = "/usr/bin/codesign";
    let (file, refused) = (path.to_string_lossy(), |why| Err(format!("signature check failed: {why}")));
    if !ask(CODESIGN, &["--verify", "--strict", &file]).await?.ok {
        return refused(format!("{file} has no valid signature"));
    }
    // It says that among its errors.
    let about = ask(CODESIGN, &["-dv", "--verbose=2", &file]).await?;
    let its = about.stderr.lines().find_map(|line| line.strip_prefix("TeamIdentifier=")).unwrap_or("unknown");
    if about.ok && its.trim() == team {
        return Ok(());
    }
    refused(format!("{file} is signed by team {its}, expected {team}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink, process};

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("boite-{name}-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        real(folder).unwrap()
    }

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn it_is_found_in_either_place_and_never_through_a_link() {
        let root = folder("computer");
        let places = Places { chatgpt: root.join("ChatGPT.app"), home: root.join("home") };
        let refused = |expected: &str| {
            let why = places.look().unwrap_err();
            assert!(why.contains(expected), "{why}");
        };
        refused("the ChatGPT desktop app is not installed");
        write(places.chatgpt.join(CODEX[1]));
        refused("not turned on in the ChatGPT app");

        let [usual, before] = places.apps();
        write(before.join(CLIENT));
        let Parts::Macos { app, home, .. } = places.look().unwrap() else { panic!() };
        assert_eq!((app, home), (before, None), "an older one is in ChatGPT itself");

        let away = root.join("away");
        write(away.join(CLIENT));
        fs::create_dir_all(usual.parent().unwrap()).unwrap();
        symlink(&away, &usual).unwrap();
        refused("reached through a link");
        fs::remove_file(&usual).unwrap();
        write(usual.join(CLIENT));
        let Parts::Macos { app, home, .. } = places.look().unwrap() else { panic!() };
        assert_eq!((app, home), (usual, Some(root.join("home/.codex"))));

        let newer = places.chatgpt.join(CODEX[0]);
        fs::create_dir_all(newer.parent().unwrap()).unwrap();
        symlink(away.join(CLIENT), newer).unwrap();
        refused("leads out of ChatGPT.app");
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn only_what_its_maker_signed_passes() {
        let folder = folder("signed");
        let file = folder.join("codex");
        fs::write(&file, "#!/bin/sh\n").unwrap();
        assert!(signed(&file, TEAM).await.unwrap_err().contains("has no valid signature"));
        // Apple signs its own, and no team does.
        let why = signed(Path::new("/bin/ls"), TEAM).await.unwrap_err();
        assert!(why.contains("is signed by team not set, expected 2DC432GLL2"), "{why}");
        fs::remove_dir_all(folder).unwrap();
    }
}
