//! Bun, which runs the plugins that are a script. The core has no Bun in it: it downloads the release that Boite is
//! developed with, checks it and keeps it for all of them, once somebody has a plugin that needs it.

use crate::{
    App,
    error::{Error, Result, refuse},
    providers::{Archive, Format, InstallFile, Shelf, bring},
};
use std::{
    env::{
        self,
        consts::{ARCH, OS},
    },
    fs,
    path::PathBuf,
};

const NAME: &str = "Bun";
/// The one that `packageManager` in `package.json` names.
const VERSION: &str = "1.4.5";

/// What is published for a machine: its name, digest and size, and the size of the program in it.
type Published = (&'static str, &'static str, u64, u64);

/// From the `SHASUMS256.txt` of the release. The baseline ones run on every processor.
fn published(os: &str, arch: &str) -> Option<Published> {
    Some(match (os, arch) {
        ("linux", "x86_64") => (
            "bun-linux-x64-baseline",
            "dcb23a18a1c2fff12d57bcef696dbbb42eb67fde29f43816ecb595459a24c463",
            51_336_091,
            107_394_952,
        ),
        ("linux", "aarch64") => (
            "bun-linux-aarch64",
            "18656a3bf0ea5641f5796ae4213b75255579a70a0fded2f337933785568cdf84",
            51_133_631,
            107_405_304,
        ),
        ("macos", "x86_64") => (
            "bun-darwin-x64",
            "a4972e778cce4b6a194d7d289f326aa61576d71d80b7a53e9da2f3739566e5fd",
            43_473_769,
            98_251_056,
        ),
        ("macos", "aarch64") => (
            "bun-darwin-aarch64",
            "b5d6bc2e13caf14e57c89661e89efd073ff16165b41bfe43882616410609cd10",
            39_827_261,
            88_661_024,
        ),
        ("windows", "x86_64") => (
            "bun-windows-x64-baseline",
            "3c081c73865e7a3453a9d514cc2ba3d699880621bcf67bb17241ff5194cb1d4b",
            54_438_042,
            115_378_776,
        ),
        ("windows", "aarch64") => (
            "bun-windows-aarch64",
            "41f57d49c3c6811888d9633c569e40b4eb1f7e92b5e5336e3abd3af03187d77a",
            49_051_344,
            100_287_576,
        ),
        _ => return None,
    })
}

/// Where it is, once it is there. `heard` is told how much of it came, from 0 to 1.
pub async fn bun(app: &'static App, heard: impl Fn(f64)) -> Result<PathBuf> {
    let told = |name| env::var_os(name).filter(|told| !told.is_empty()).map(PathBuf::from);
    // The Boite Server app of a phone runs with a Bun that is made for one.
    let given = told("BOITE_BUN").or_else(|| Some(told("BOITE_ANDROID_SERVER_ROOT")?.join("bin/bun")));
    if let Some(given) = given {
        return Ok(given);
    }
    let Some((name, sha256, archive_bytes, bytes)) = published(OS, ARCH) else {
        refuse!(
            { "says": "plugin-runtime", "runtime": NAME, "os": OS, "arch": ARCH },
            "There is no {NAME} for {OS} on {ARCH}, which this plugin runs with."
        );
    };
    let home = home(app);
    let _alone = app.repositories.lock(home.clone()).await;
    let shelf = Shelf::at(home);
    let path = format!("{name}/bun{}", env::consts::EXE_SUFFIX);
    let program = shelf.folder(VERSION).join(&path);
    // A release has its name once it is whole. One that lost its program since is brought again.
    if program.is_file() {
        return Ok(program);
    }
    if shelf.folder(VERSION).exists() {
        fs::remove_dir_all(shelf.folder(VERSION))?;
    }
    let archive = Archive {
        version: VERSION.into(),
        arch: None,
        format: Format::Zip,
        url: format!("https://github.com/oven-sh/bun/releases/download/bun-v{VERSION}/{name}.zip"),
        sha256: sha256.into(),
        archive_bytes,
        files: vec![InstallFile { path, bytes }],
        latest: None,
    };
    let part = shelf.part(&archive)?;
    bring::check_room(NAME, &archive, &part)?;
    let download = bring::download(NAME, &archive, &part, |came| heard(came as f64 / archive_bytes as f64));
    if let Err(error) = download.await {
        let why = error.problem().message;
        return Err(Error::Unavailable(format!("{NAME}, which this plugin runs with, could not be downloaded: {why}")));
    }
    bring::check(&archive, &part).await?;
    bring::shelve(shelf, archive, &part).await?;
    Ok(program)
}

fn home(app: &'static App) -> PathBuf {
    app.dir.join("tools").join("bun")
}

/// What Bun is told before the script: to read no settings of the folder it is started in.
pub fn flags(app: &'static App) -> Result<[String; 2]> {
    let settings = home(app).join("bunfig.toml");
    if !settings.exists() {
        fs::create_dir_all(home(app))?;
        fs::write(&settings, "")?;
    }
    Ok([format!("--config={}", settings.display()), "--no-env-file".into()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_release_boite_is_developed_with() {
        let package = concat!(env!("CARGO_MANIFEST_DIR"), "/../../package.json");
        let package = fs::read_to_string(package).unwrap();
        assert!(package.contains(&format!("\"packageManager\": \"bun@{VERSION}\"")), "bun is another one there");
        for os in ["linux", "macos", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                assert_eq!(published(os, arch).unwrap().1.len(), 64, "{os} {arch}");
            }
        }
    }
}
