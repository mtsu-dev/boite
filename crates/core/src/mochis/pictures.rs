//! The pictures that mochis wear, each a file named after its bytes. A robot needs none.

use super::{all, by_name, called, folder::hex, profile};
use crate::{
    App, disk,
    error::{Error, Result, refuse},
    router::Ctx,
    store::Tx,
};
use api::mochis::{Picture, PictureData, Profile, PutPictureParams, SetAvatarParams, Who};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};

const LARGEST: usize = 512 * 1024;
/// How long one that nobody wears is kept: a person who tries several wears one of them soon.
const UNWORN: Duration = Duration::from_secs(24 * 60 * 60);
/// What each kind is called, the name of its file, and how its bytes begin.
const KINDS: [(&str, &str, &[u8]); 4] = [
    ("image/png", "png", b"\x89PNG\r\n\x1a\n"),
    ("image/jpeg", "jpg", b"\xff\xd8\xff"),
    ("image/webp", "webp", b"RIFF"),
    ("image/gif", "gif", b"GIF8"),
];

pub async fn put(ctx: Ctx, asked: PutPictureParams) -> Result<Picture> {
    let kinds = KINDS.map(|(kind, ..)| kind).join(", ");
    let picture = asked.data_url.strip_prefix("data:").and_then(|url| url.split_once(";base64,"));
    let kind = picture.and_then(|(kind, bytes)| Some((KINDS.into_iter().find(|known| known.0 == kind)?, bytes)));
    let Some(((kind, extension, start), text)) = kind else {
        refuse!("dataUrl: expected data:<type>;base64,<bytes> with a type among {kinds}");
    };
    if text.len() > LARGEST.div_ceil(3) * 4 {
        refuse!("dataUrl: expected a base64 data: URL of at most {LARGEST} bytes");
    }
    let bytes = BASE64_STANDARD.decode(text).unwrap_or_default();
    if !bytes.starts_with(start) {
        refuse!("dataUrl: the bytes are not a {kind} image");
    }
    forget_unworn(ctx.app)?;
    let id = hex(&bytes)[..16].to_string();
    disk::write_whole(&folder(ctx.app).join(format!("{id}.{extension}")), bytes)?;
    Ok(Picture { avatar: format!("img:{id}") })
}

pub async fn get(ctx: Ctx, asked: Picture) -> Result<PictureData> {
    let Some((kind, path)) = find(ctx.app, &asked.avatar) else {
        return Err(Error::missing("picture", &asked.avatar));
    };
    Ok(PictureData { data_url: format!("data:{kind};base64,{}", BASE64_STANDARD.encode(fs::read(path)?)) })
}

pub fn has(app: &App, avatar: &str) -> bool {
    find(app, avatar).is_some()
}

/// An agent dresses its mochi, or another one that its person asked for.
pub fn wear(tx: &mut Tx, asked: SetAvatarParams) -> Result<Profile> {
    let mochi = match &asked.agent {
        Some(name) => by_name(tx, name)?,
        None => called(tx, Who { thread_id: Some(asked.thread_id), agent_id: None })?,
    };
    let seen = mochi.profile.revision;
    profile::change(tx, mochi, seen, [("avatar".to_string(), json!(asked.avatar))].into_iter().collect())
}

fn folder(app: &App) -> PathBuf {
    app.dir.join("agent-pictures")
}

fn find(app: &App, avatar: &str) -> Option<(&'static str, PathBuf)> {
    let id = avatar.strip_prefix("img:")?;
    if id.len() != 16 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let of = |(kind, extension, _): (&'static str, &str, _)| (kind, folder(app).join(format!("{id}.{extension}")));
    KINDS.into_iter().map(of).find(|(_, path)| path.is_file())
}

fn forget_unworn(app: &'static App) -> Result<()> {
    let Ok(files) = fs::read_dir(folder(app)) else { return Ok(()) };
    let worn: HashSet<String> = app.read(|view| all(view))?.into_iter().map(|mochi| mochi.profile.own.avatar).collect();
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let id = format!("img:{}", name.split('.').next().unwrap_or_default());
        let age = file.metadata()?.modified()?;
        if !worn.contains(&id) && SystemTime::now().duration_since(age).unwrap_or_default() > UNWORN {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}
