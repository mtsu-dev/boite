//! The pictures that mochis wear, each a file named after its bytes. A robot needs none.

use super::{all, profile, settings::meant};
use crate::{
    App, disk,
    error::{Error, Result, refuse},
    router::Ctx,
    store::Tx,
    token::hash,
    words,
};
use api::mochis::{Draft, Picture, PictureData, Profile, PutPictureParams, SetAvatarParams};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use unicode_segmentation::UnicodeSegmentation;

const LARGEST: usize = 512 * 1024;
/// The longest name of what one wears.
const LONGEST: usize = 40;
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
    let id = hash(&bytes)[..16].to_string();
    disk::write_whole(&folder(ctx.app).join(format!("{id}.{extension}")), bytes)?;
    Ok(Picture { avatar: format!("img:{id}") })
}

pub async fn get(ctx: Ctx, asked: Picture) -> Result<PictureData> {
    let found = data_url(ctx.app, &asked.avatar);
    Ok(PictureData { data_url: found.ok_or_else(|| Error::missing("picture", &asked.avatar))? })
}

pub fn data_url(app: &App, avatar: &str) -> Option<String> {
    let (kind, path) = find(app, avatar)?;
    Some(words::data_url(kind, &fs::read(path).ok()?))
}

pub fn has(app: &App, avatar: &str) -> bool {
    find(app, avatar).is_some()
}

/// What a mochi can wear.
pub const EXPECTED: &str = "one or two characters (an emoji, letters), a robot code such as bot:d.1.2.3.4.1.1.0, an \
                            imported picture (img:<16 hex digits>), or \"\" for the robot its id draws";

/// What `own` would wear, if a mochi can.
pub fn checked(app: &App, avatar: &str, own: &Draft) -> Result<String> {
    let avatar = avatar.trim();
    let is_picture = id_of(avatar).is_some();
    if is_picture && avatar != own.avatar && !has(app, avatar) {
        refuse!(
            "avatar: {avatar} is no picture this machine holds; import the image first (boite settings mochi picture \
             <file>)"
        );
    }
    let is_short = avatar.encode_utf16().count() <= LONGEST && avatar.graphemes(true).nth(2).is_none();
    if !is_short && !is_picture && !is_robot(avatar) {
        refuse!("avatar: expected {EXPECTED}");
    }
    Ok(avatar.into())
}

/// A family, the four parts of its face, and the three it can have besides.
fn is_robot(avatar: &str) -> bool {
    let Some((family, parts)) = avatar.strip_prefix("bot:").and_then(|code| code.split_once('.')) else {
        return false;
    };
    let parts: Vec<_> = parts.split('.').collect();
    let is_part = |part: &&str| matches!(part.len(), 1 | 2) && part.bytes().all(|byte| byte.is_ascii_digit());
    matches!(family, "a" | "b" | "c" | "d") && matches!(parts.len(), 4 | 7) && parts.iter().all(is_part)
}

/// An agent dresses its mochi, or another one that its person asked for.
pub fn wear(tx: &mut Tx, asked: SetAvatarParams) -> Result<Profile> {
    let mochi = meant(tx, asked.thread_id, asked.agent.as_deref())?;
    let seen = mochi.profile.revision;
    let avatar = checked(tx.app, &asked.avatar, &mochi.profile.own)?;
    profile::change(tx, mochi, seen, [("avatar".to_string(), json!(avatar))].into_iter().collect())
}

fn folder(app: &App) -> PathBuf {
    app.dir.join("agent-pictures")
}

/// The name of the picture that a mochi wears, if it is one.
fn id_of(avatar: &str) -> Option<&str> {
    avatar.strip_prefix("img:").filter(|id| id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn find(app: &App, avatar: &str) -> Option<(&'static str, PathBuf)> {
    let id = id_of(avatar)?;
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
