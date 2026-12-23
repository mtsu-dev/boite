//! `agent-desktop`, which reads the windows of a desktop and presses what is in them. It is a program of somebody else:
//! one release of it, checked against its digest, so that every machine runs the one Boite was tried with.

use super::{active, needed};
use crate::{
    App,
    error::{Error, Result},
    providers::{Archive, Format, InstallFile, Shelf, bring},
    router::Ctx,
};
use api::{desktop::ToolAnswer, threads::ThreadParams};
use std::{
    env::consts::{ARCH, OS},
    fs,
    path::PathBuf,
};

const NAME: &str = "agent-desktop";
const VERSION: &str = "1.4.1";
const URL: &str = "https://registry.npmjs.org/agent-desktop/-/agent-desktop-1.4.1.tgz";
const SHA256: &str = "27ea031124b5f7eacb687644f122ffc1545dd967837e783085539f37465449c9";
const BYTES: u64 = 19_206_529;

/// A file of the release: what it is called there, its size, and how the tool looks for it.
type Wanted = (&'static str, u64, &'static str);

/// What a system needs, the program last: it is not there before the rest is.
fn wanted(os: &str, arch: &str) -> Option<&'static [Wanted]> {
    Some(match (os, arch) {
        ("linux", "x86_64") => &[
            ("agent-desktop-linux-clipboard-owner-linux-x64", 1_958_880, "agent-desktop-linux-clipboard-owner"),
            ("agent-desktop-linux-x64", 8_762_240, NAME),
        ],
        ("linux", "aarch64") => &[
            ("agent-desktop-linux-clipboard-owner-linux-arm64", 1_659_728, "agent-desktop-linux-clipboard-owner"),
            ("agent-desktop-linux-arm64", 7_025_400, NAME),
        ],
        ("macos", "x86_64") => &[
            ("agent-desktop-macos-helper-darwin-x64", 572_084, "agent-desktop-macos-helper"),
            ("agent-desktop-darwin-x64", 5_218_052, NAME),
        ],
        ("macos", "aarch64") => &[
            ("agent-desktop-macos-helper-darwin-arm64", 547_040, "agent-desktop-macos-helper"),
            ("agent-desktop-darwin-arm64", 4_405_136, NAME),
        ],
        ("windows", "x86_64") => &[("agent-desktop-win32-x64.exe", 4_483_584, "agent-desktop.exe")],
        ("windows", "aarch64") => &[("agent-desktop-win32-arm64.exe", 3_905_536, "agent-desktop.exe")],
        _ => return None,
    })
}

pub async fn tool(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<ToolAnswer> {
    app.read(|view| active(view, thread_id))?;
    needed(app).await?;
    let path = installed(app).await.map_err(|error| match error {
        // Whoever has one of their own can go on with it.
        Error::Refused(why) => Error::Unavailable(why),
        error => error,
    })?;
    Ok(ToolAnswer { path, version: VERSION.into() })
}

async fn installed(app: &'static App) -> Result<PathBuf> {
    let Some(files) = wanted(OS, ARCH) else {
        return Err(Error::Refused(format!("{NAME} {VERSION} has no release for {OS} on {ARCH}.")));
    };
    let home = app.dir.join("tools").join(NAME);
    let _alone = app.repositories.lock(home.clone()).await;
    let shelf = Shelf::at(home);
    let folder = shelf.folder(VERSION).join("package").join("bin");
    let program = folder.join(files.last().map_or(NAME, |file| file.2));
    let is_whole = |(_, bytes, here): &Wanted| fs::metadata(folder.join(here)).is_ok_and(|file| file.len() == *bytes);
    if files.iter().all(is_whole) {
        return Ok(program);
    }
    // A file of it was cut short or taken away.
    if shelf.folder(VERSION).exists() {
        fs::remove_dir_all(shelf.folder(VERSION))?;
    }
    let archive = archive(files);
    let part = shelf.part(SHA256)?;
    bring::check_room(NAME, &archive, &part)?;
    bring::download(NAME, &archive, &part, |_| {}).await?;
    bring::check(NAME, &archive, &part).await?;
    bring::shelve(shelf, archive, &part).await?;
    for (there, _, here) in files {
        fs::rename(folder.join(there), folder.join(here))?;
    }
    Ok(program)
}

fn archive(files: &[Wanted]) -> Archive {
    let file = |(there, bytes, _): &Wanted| InstallFile { path: format!("package/bin/{there}"), bytes: *bytes };
    Archive {
        version: VERSION.into(),
        arch: None,
        format: Format::Tgz,
        url: URL.into(),
        sha256: SHA256.into(),
        archive_bytes: BYTES,
        files: files.iter().map(file).collect(),
        latest: None,
    }
}
