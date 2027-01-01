//! Bun, which runs the plugins that are a script. The core has no Bun in it: it downloads the release that Boite is
//! developed with, checks it and keeps it for all of them, once somebody has a plugin that needs it.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    providers::{Archive, Format, InstallFile, Shelf, bring},
    web,
};
use std::{
    env::{
        self,
        consts::{ARCH, OS},
    },
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::time::timeout;

const NAME: &str = "Bun";
/// The one that `packageManager` in `package.json` names.
const VERSION: &str = "1.5.0";

/// The one of an earlier Boite that plugins run with until this core ends, as this one's could not be brought.
static EARLIER: OnceLock<PathBuf> = OnceLock::new();

/// How long its server may take to answer when there is an earlier one.
const ANSWER: Duration = Duration::from_secs(5);

/// What is published for a machine: its name, digest and size, and the size of the program in it.
type Published = (&'static str, &'static str, u64, u64);

/// From the `SHASUMS256.txt` of the release. The baseline ones run on every processor.
fn published(os: &str, arch: &str) -> Option<Published> {
    Some(match (os, arch) {
        ("linux", "x86_64") => (
            "bun-linux-x64-baseline",
            "95e57eecbe15d4570b0353bad0e9eee33656c8a4e533aee867781adbe2da701d",
            79_855_524,
            159_201_928,
        ),
        ("linux", "aarch64") => (
            "bun-linux-aarch64",
            "24f0230bcb70747cf48920197a22ba4e057d67636381a3a764b6a77f7062f159",
            76_281_633,
            142_603_096,
        ),
        ("macos", "x86_64") => (
            "bun-darwin-x64",
            "02fc11bf84ae4fc0ff8b63e744f4e25599a277109e144f65b0e2f491bc9e29d5",
            72_715_881,
            150_716_944,
        ),
        ("macos", "aarch64") => (
            "bun-darwin-aarch64",
            "f194c2c97c18cf3b1e55b5be86bcc6f31d8fb614e196da266986df44027e6e67",
            67_869_248,
            138_704_976,
        ),
        ("windows", "x86_64") => (
            "bun-windows-x64-baseline",
            "b6f2774ac46a886adfc51882b1246fb2bc7ea54eda23de045877c09c65990238",
            81_664_491,
            162_563_160,
        ),
        ("windows", "aarch64") => (
            "bun-windows-aarch64",
            "57487677cf4310a3770b6eab8758611cb267a40b50df5f13eefd0bcdff2e42c5",
            77_585_480,
            149_105_752,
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
    let shelf = Shelf::at(home.clone());
    let path = format!("{name}/bun{}", env::consts::EXE_SUFFIX);
    let program = shelf.folder(VERSION).join(&path);
    // A release has its name once it is whole. One that lost its program since is brought again.
    if program.is_file() {
        return Ok(program);
    }
    if let Some(earlier) = EARLIER.get().filter(|earlier| earlier.is_file()) {
        return Ok(earlier.clone());
    }
    let archive = Archive {
        version: VERSION.into(),
        arch: None,
        format: Format::Zip,
        url: format!("https://github.com/oven-sh/bun/releases/download/bun-v{VERSION}/{name}.zip"),
        sha256: sha256.into(),
        archive_bytes,
        files: vec![InstallFile { path: path.clone(), bytes }],
        latest: None,
    };
    let Some(earlier) = earlier(&home, &path) else {
        brought(shelf, archive, heard).await?;
        return Ok(program);
    };
    // A machine that is offline after an update goes on with what ran its plugins before it, without a wait for the
    // tries of a download.
    let done = match timeout(ANSWER, web::length(&archive.url)).await {
        Ok(Ok(_)) => brought(shelf, archive, heard).await,
        Ok(Err(error)) => Err(error.into()),
        Err(late) => Err(anyhow::Error::from(late).into()),
    };
    let Err(error) = done else {
        return Ok(program);
    };
    log!("plugins run with {} for now: {error:?}", earlier.display());
    _ = EARLIER.set(earlier.clone());
    Ok(earlier)
}

/// Downloads a release, checks it and puts it on the shelf.
async fn brought(shelf: Shelf, archive: Archive, heard: impl Fn(f64)) -> Result<()> {
    if shelf.folder(VERSION).exists() {
        fs::remove_dir_all(shelf.folder(VERSION))?;
    }
    let part = shelf.part(&archive)?;
    bring::check_room(NAME, &archive, &part)?;
    let download = bring::download(NAME, &archive, &part, |came| heard(came as f64 / archive.archive_bytes as f64));
    if let Err(error) = download.await {
        let why = error.problem().message;
        return Err(Error::Unavailable(format!("{NAME}, which this plugin runs with, could not be downloaded: {why}")));
    }
    bring::check(&archive, &part).await?;
    bring::shelve(shelf, archive, &part).await
}

/// The last one that was brought here under another version. What is hidden was left half unpacked.
fn earlier(home: &Path, path: &str) -> Option<PathBuf> {
    let whole = fs::read_dir(home).ok()?.flatten().filter(|one| !one.file_name().as_encoded_bytes().starts_with(b"."));
    let all = whole.map(|version| version.path().join(path));
    all.filter(|program| program.is_file())
        .max_by_key(|program| fs::metadata(program).and_then(|is| is.modified()).ok())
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
