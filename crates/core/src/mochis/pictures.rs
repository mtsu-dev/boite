//! The pictures that mochis wear, each a file named after its bytes. A robot needs none.

use super::{Mochi, all, meant, profile};
use crate::{
    App, disk,
    error::{Error, Result, refuse},
    router::Ctx,
    store::Tx,
    token::hash,
    words,
};
use api::mochis::{Picture, PictureData, Profile, PutPictureParams, SetAvatarParams};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use unicode_segmentation::UnicodeSegmentation;

const LARGEST: usize = 512 * 1024;
/// How long one that nobody wears is kept: a person who tries several wears one of them soon.
const UNWORN: Duration = Duration::from_secs(24 * 60 * 60);
/// How many of those there may be, for agents bring pictures too.
const SPARE: usize = 32;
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
        return Err(wrong(format!("expected data:<type>;base64,<bytes> with a type among {kinds}"), json!({})));
    };
    let too_large = || {
        let why = format!("expected a base64 data: URL of at most {LARGEST} bytes");
        Err(wrong(why, json!({ "max": LARGEST })))
    };
    if text.len() > LARGEST.div_ceil(3) * 4 {
        return too_large();
    }
    let bytes = BASE64_STANDARD.decode(text).unwrap_or_default();
    if bytes.len() > LARGEST {
        return too_large();
    }
    if !bytes.starts_with(start) {
        return Err(wrong(format!("the bytes are not a {kind} image"), json!({ "expected": kind })));
    }
    let id = hash(&bytes)[..16].to_string();
    disk::write_whole(&folder(ctx.app).join(format!("{id}.{extension}")), bytes)?;
    forget_unworn(ctx.app)?;
    Ok(Picture { avatar: format!("img:{id}") })
}

fn wrong(why: String, mut about: Value) -> Error {
    about["field"] = json!("dataUrl");
    Error::Because(format!("dataUrl: {why}"), about)
}

pub async fn get(ctx: Ctx, asked: Picture) -> Result<PictureData> {
    let found = data_url(ctx.app, &asked.avatar);
    let missing = || {
        let why = format!("{} is no picture this machine holds", asked.avatar);
        Error::Gone(why, json!({ "field": "avatar" }))
    };
    Ok(PictureData { data_url: found.ok_or_else(missing)? })
}

/// The face that an agent asks for.
pub fn wanted(avatar: String) -> Result<String> {
    if !is_face(avatar.trim()) {
        refuse!(
            "avatar: expected one or two characters (an emoji, letters), a robot code such as bot:d.1.2.3.4.1.1.0, an imported picture (img:<16 hex digits>), or \"\" for the robot its id draws"
        );
    }
    Ok(avatar)
}

fn is_face(avatar: &str) -> bool {
    let is_robot = avatar.strip_prefix("bot:").is_some_and(|code| {
        let mut parts = code.split('.');
        let kind = parts.next().is_some_and(|kind| matches!(kind, "a" | "b" | "c" | "d"));
        let numbers: Vec<_> = parts.collect();
        let is_number = |part: &&str| matches!(part.len(), 1 | 2) && part.bytes().all(|byte| byte.is_ascii_digit());
        kind && matches!(numbers.len(), 4 | 7) && numbers.iter().all(is_number)
    });
    let is_picture = avatar
        .strip_prefix("img:")
        .is_some_and(|id| id.len() == 16 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
    is_robot || is_picture || avatar.graphemes(true).count() <= 2
}

/// The face that a mochi has, for another to wear: one that nobody chose is drawn from its id.
pub fn face(mochi: &Mochi) -> String {
    let avatar = &mochi.profile.own.avatar;
    if avatar.is_empty() { robot(&mochi.profile.id.to_string()) } else { avatar.clone() }
}

/// The robot that every client draws for these words.
pub fn robot(seed: &str) -> String {
    const EYES: [(u8, u8); 8] = [(0, 1), (1, 2), (4, 4), (5, 3), (6, 2), (7, 6), (7, 10), (8, 7)];
    const HATS: [u8; 8] = [0, 3, 5, 2, 4, 6, 7, 9];
    let mut hash = seed.chars().fold(2_166_136_261_u32, |hash, letter| (hash ^ letter as u32).wrapping_mul(16_777_619));
    let mut pick = |most: u32| {
        hash = (hash ^ (hash >> 13)).wrapping_mul(1_274_126_177);
        (hash as i32).unsigned_abs() % most
    };
    let (shape, color, (eyes, mouth), hat) = (pick(6), pick(9), EYES[pick(8) as usize], HATS[pick(8) as usize]);
    format!("bot:d.{shape}.{color}.{eyes}.{hat}.{mouth}.1.0")
}

pub fn data_url(app: &App, avatar: &str) -> Option<String> {
    let (kind, path) = find(app, avatar)?;
    Some(words::data_url(kind, &fs::read(path).ok()?))
}

pub fn has(app: &App, avatar: &str) -> bool {
    find(app, avatar).is_some()
}

/// An agent dresses its mochi, or another one that its person asked for.
pub fn wear(tx: &mut Tx, asked: SetAvatarParams) -> Result<Profile> {
    let mochi = meant(tx, asked.thread_id, asked.agent.as_deref())?;
    let seen = mochi.profile.revision;
    profile::change(tx, mochi, seen, [("avatar".to_string(), json!(wanted(asked.avatar)?))].into_iter().collect())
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
    let mut unworn = vec![];
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if !worn.contains(&format!("img:{}", name.split('.').next().unwrap_or_default())) {
            unworn.push((file.metadata()?.modified()?, file.path()));
        }
    }
    unworn.sort_by(|one, other| other.cmp(one));
    let is_old = |at: &SystemTime| SystemTime::now().duration_since(*at).unwrap_or_default() > UNWORN;
    for (_, (_, path)) in unworn.iter().enumerate().filter(|(at, (since, _))| *at >= SPARE || is_old(since)) {
        fs::remove_file(path)?;
    }
    Ok(())
}
