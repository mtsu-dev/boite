//! Files that go with a prompt.
//!
//! Each is stored once, as `files/<id>/<name>` in the data folder, and its id comes from its bytes. It is out of sight
//! until it is complete. The journal says which part of a message [holds](hold) it: one that nobody holds any more
//! [leaves](let_go).

mod copies;
mod incoming;
mod limits;

pub use copies::given;
pub use incoming::{Incoming, forget};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    messages::Place,
    providers::models,
    router::Routes,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    DONE, ThreadId, Time,
    accounts::Account,
    attachments::{Append, Begin, Cancel, Images, ImagesParams, LARGEST, Read, Release, Sent, Supported, Upload},
    composer::Named,
    messages::{Artifact, Attachment, File, Image, Kind, Outline, Part},
    projects::Project,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Cursor, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

/// How long a file waits for the prompt it was sent for.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
/// The longer side of the copy of an image that stands in its place until it is there.
const BLUR: u32 = 16;

pub fn routes(routes: &mut Routes) {
    routes.call::<Begin, _>(incoming::begin);
    routes.call::<Append, _>(incoming::append);
    routes.call::<Cancel, _>(incoming::cancel);
    routes.call::<Upload, _>(|ctx, asked| {
        in_background(move || {
            limits::check(std::slice::from_ref(&asked.attachment))?;
            Ok(Sent { id: store(ctx.app, &asked.attachment)?.id })
        })
    });
    // Another prompt may be about to name the same file: it leaves with those that nobody named.
    routes.read::<Release>(|_, _| Ok(DONE));
    routes.call::<Read, _>(copies::read);
    routes.read::<Images>(|view, ImagesParams { project_id, provider_id, account_id, model }| {
        view.get::<Project>(project_id)?;
        let provider = view.app.providers.get(&provider_id)?;
        if view.get::<Account>(account_id)?.provider_id != provider.id {
            return Err(Error::Invalid(format!("accountId: expected an account of {}", provider.name)));
        }
        Ok(Supported { supported: models::blind(view, &provider, account_id, model.as_deref())?.is_none() })
    });
}

/// The disk has its own threads.
pub async fn in_background<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    spawn_blocking(work).await?
}

/// A file the journal knows.
pub struct Stored {
    pub id: String,
    /// On the disk.
    name: String,
    pub outline: Outline,
}

impl Stored {
    pub fn find(db: &Db, id: &str) -> Result<Option<Self>> {
        let read = |row: &rusqlite::Row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
        let Some((name, outline)) = db.all("SELECT name, outline FROM files WHERE id = ?1", [id], read)?.pop() else {
            return Ok(None);
        };
        Ok(Some(Self { id: id.into(), name, outline: serde_json::from_str(&outline)? }))
    }

    /// The one a prompt names, as `upload:<id>:<bytes>`.
    fn named(db: &Db, data: &str) -> Result<Self> {
        match Self::find(db, id_in(data))? {
            Some(file) if file.name() == data => Ok(file),
            _ => refuse!("This file is no longer on this machine. Attach it again."),
        }
    }

    /// How a prompt names it.
    pub fn name(&self) -> String {
        format!("upload:{}:{}", self.id, self.bytes())
    }

    pub fn bytes(&self) -> u64 {
        self.outline.bytes.unwrap_or_default()
    }

    pub fn path(&self, app: &App) -> PathBuf {
        folder(app, &self.id).join(&self.name)
    }

    /// Whether nobody took it away or cut it.
    fn is_whole(&self, app: &App) -> bool {
        fs::metadata(self.path(app)).is_ok_and(|found| found.len() == self.bytes())
    }
}

fn folder(app: &App, id: &str) -> PathBuf {
    app.dir.join("files").join(id)
}

/// The id in `upload:<id>:<bytes>`.
pub fn id_in(data: &str) -> &str {
    data.strip_prefix("upload:").and_then(|named| named.split(':').next()).unwrap_or_default()
}

fn is_named(data: &str) -> bool {
    data.starts_with("upload:")
}

/// Has the core keep the files of a prompt before it is said: from here on, all of them are named.
pub fn settle(app: &'static App, files: &mut [Attachment], sent: &[Option<String>]) -> Result<()> {
    for (file, id) in files.iter_mut().zip(sent) {
        let Some(id) = id else { continue };
        let Some(stored) = app.read(|view| Stored::find(view, id))? else {
            refuse!("This file is no longer on this machine. Attach it again.");
        };
        file.data = stored.name();
    }
    limits::check(files)?;
    for file in files.iter_mut() {
        if !is_named(&file.data) {
            file.data = store(app, file)?.name();
        }
        if !app.read(|view| Stored::named(view, &file.data))?.is_whole(app) {
            refuse!("{}: missing or changed upload on this machine. Attach the file again.", limits::label(file, 0));
        }
    }
    Ok(())
}

/// Has the core keep one file, unless an upload just did, and gives the id for something to name it by.
pub fn receive(app: &'static App, file: &Attachment) -> Result<String> {
    limits::check(std::slice::from_ref(file))?;
    let kept = if is_named(&file.data) { app.read(|view| Stored::named(view, &file.data)) } else { store(app, file) };
    Ok(kept?.id)
}

/// The files that something names by their ids, as a prompt has them.
pub fn by_id(app: &App, db: &Db, files: &[Named]) -> Result<Vec<Attachment>> {
    let whole = |Named { kind, mime_type, name, asset_id }: &Named| {
        let Some(file) = Stored::find(db, asset_id)?.filter(|file| file.is_whole(app)) else {
            let missing = "composer.assetId: a file is no longer on this machine. Attach it again.";
            return Err(Error::NotFound(missing.into()));
        };
        Ok(Attachment { kind: *kind, mime_type: mime_type.clone(), data: file.name(), name: name.clone() })
    };
    let files = files.iter().map(whole).collect::<Result<Vec<_>>>()?;
    limits::check(&files)?;
    Ok(files)
}

/// Keeps a file that came whole.
fn store(app: &'static App, file: &Attachment) -> Result<Stored> {
    let Ok(bytes) = BASE64_STANDARD.decode(&file.data) else {
        refuse!("{}: expected the bytes of the file in base64", limits::label(file, 0));
    };
    write(app, &bytes, file.name.as_deref().unwrap_or_default(), &file.mime_type)
}

pub fn write(app: &'static App, bytes: &[u8], name: &str, mime_type: &str) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    fs::write(&draft, bytes)?;
    let kept = keep(app, &draft, Sha256::digest(bytes).into(), name, mime_type);
    let _ = fs::remove_file(&draft);
    kept
}

/// Keeps a file of this machine as it is now, if it weighs `most` bytes at the most.
pub fn copy(app: &'static App, from: &Path, name: &str, mime_type: &str, most: u64) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    let copied = (|| {
        // The system shares the blocks of the two files where it can.
        let mut copy = fs::File::create_new(&draft)?;
        if io::copy(&mut fs::File::open(from)?.take(most + 1), &mut copy)? > most {
            refuse!("{name} is over the {} MB a file may weigh.", most >> 20);
        }
        let (mut copy, mut hash) = (fs::File::open(&draft)?, Sha256::new());
        let mut piece = vec![0; 1 << 20];
        while let read @ 1.. = copy.read(&mut piece)? {
            hash.update(&piece[..read]);
        }
        keep(app, &draft, hash.finalize().into(), name, mime_type)
    })();
    let _ = fs::remove_file(&draft);
    copied
}

/// Gives a complete file its place, unless the same bytes have one.
fn keep(app: &'static App, draft: &Path, hash: [u8; 32], name: &str, mime_type: &str) -> Result<Stored> {
    let id = id(hash);
    let known = app.read(|view| Stored::find(view, &id))?;
    let file = match known {
        Some(file) => file,
        None => Stored { id, name: on_disk(name), outline: outline(draft, mime_type)? },
    };
    app.write(|tx| {
        if !file.is_whole(app) {
            let (path, folder) = (file.path(app), folder(app, &file.id));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder)?;
            fs::rename(draft, &path)?;
            // An agent that changes it would change what was said.
            let mut access = fs::metadata(&path)?.permissions();
            access.set_readonly(true);
            fs::set_permissions(&path, access)?;
        }
        let sql = "INSERT INTO files (id, name, outline) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING";
        tx.execute(sql, (&file.id, &file.name, serde_json::to_string(&file.outline)?))?;
        await_prompt(tx, &file.id)
    })?;
    Ok(file)
}

/// Gives a file that nobody holds a day more, for the prompt that is about to name it.
fn await_prompt(tx: &mut Tx, id: &str) -> Result<()> {
    let until = tx.now + KEPT;
    tx.execute("UPDATE files SET until = ?2 WHERE id = ?1", (id, until))?;
    if tx.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [serde_json::to_string(&Timer::Files)?])?.is_none() {
        timers::set(tx, &Timer::Files, until)?;
    }
    Ok(())
}

/// The start of a hash in the shape of a random UUID, which is what the clients take for the name of a file.
fn id(hash: [u8; 32]) -> String {
    let mut hex = hash[..16].iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    hex.replace_range(12..13, "4");
    hex.replace_range(16..17, ["8", "9", "a", "b"][usize::from(hash[8] % 4)]);
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

/// A name that every system takes, with the end of the one that was given: its extension says how to open it.
fn on_disk(name: &str) -> String {
    let safe = |letter: char| letter.is_alphanumeric() || "._ -".contains(letter);
    let letters = name.chars().map(|letter| if safe(letter) { letter } else { '_' }).collect::<Vec<_>>();
    let end = letters[letters.len().saturating_sub(72)..].iter().collect::<String>();
    // Some names are devices on Windows, and one that starts with a dash is an option.
    format!("file-{}", end.trim_end_matches(['.', ' ']))
}

/// What a page shows of a file.
fn outline(path: &Path, mime_type: &str) -> Result<Outline> {
    let bytes = Some(fs::metadata(path)?.len());
    let mut outline = Outline { data_deferred: Some(true), bytes, ..Outline::default() };
    if mime_type.starts_with("image/")
        && let Some((width, height, preview)) = picture(path)
    {
        (outline.width, outline.height, outline.preview) = (Some(width), Some(height), preview);
    }
    Ok(outline)
}

/// An image that can be drawn, and which of its sides is up.
fn opened(path: &Path) -> Option<(impl ImageDecoder, Orientation)> {
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Some((decoder, turn))
}

/// The size an image is drawn at, and a blur of it.
fn picture(path: &Path) -> Option<(u32, u32, Option<String>)> {
    let (decoder, turn) = opened(path)?;
    let (width, height) = decoder.dimensions();
    let blur = DynamicImage::from_decoder(decoder).ok().and_then(|image| {
        let (mut blur, mut png) = (image.thumbnail(BLUR, BLUR), Cursor::new(vec![]));
        blur.apply_orientation(turn);
        blur.to_rgba8().write_to(&mut png, ImageFormat::Png).ok()?;
        Some(format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png.into_inner())))
    });
    use Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    let lies = matches!(turn, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH);
    Some(if lies { (height, width, blur) } else { (width, height, blur) })
}

/// The part that a message keeps of a file a prompt names. The message holds the file from here on.
pub fn hold(tx: &mut Tx, Place { message, index }: Place, part: &Part) -> Result<Option<Part>> {
    let file = match part {
        Part::Image(Image { data, .. }) | Part::File(File { data, .. }) if is_named(data) => Stored::named(tx, data)?,
        // One of an old journal may be gone.
        Part::Artifact(Artifact { id, .. }) => match Stored::find(tx, id)? {
            Some(file) => file,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let sql = "INSERT OR REPLACE INTO holds (file, message, idx) VALUES (?1, ?2, ?3)";
    tx.execute(sql, (&file.id, message, index as i64))?;
    tx.execute("UPDATE files SET until = NULL WHERE id = ?1", [&file.id])?;
    let mut part = part.clone();
    // One that is too large to travel stays named.
    if file.bytes() <= LARGEST
        && let Part::Image(Image { data, outline, .. }) | Part::File(File { data, outline, .. }) = &mut part
    {
        (*data, *outline) = (String::new(), file.outline);
    }
    Ok(Some(part))
}

/// What has this name holds these files from here on, by their ids, and no other. It lets one go when its prompt is sent,
/// which may name the file a moment later.
pub fn hold_all(tx: &mut Tx, name: &str, files: &HashSet<&str>) -> Result<()> {
    let before = all_held(tx, "name = ?1", name)?;
    for id in files.iter().filter(|id| !before.iter().any(|held| held == *id)) {
        tx.execute("INSERT INTO holds (file, name) VALUES (?1, ?2)", (id, name))?;
        tx.execute("UPDATE files SET until = NULL WHERE id = ?1", [id])?;
    }
    for id in before.iter().filter(|id| !files.contains(&***id)) {
        tx.execute("DELETE FROM holds WHERE name = ?1 AND file = ?2", (name, id))?;
        await_prompt(tx, id)?;
    }
    Ok(())
}

/// A conversation is gone for good, and what was named after it.
pub fn forget_thread(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let files = all_held(tx, "name LIKE '%/' || ?1", thread)?;
    tx.execute("DELETE FROM holds WHERE name LIKE '%/' || ?1", [thread])?;
    let_go(tx, files)
}

/// The file a part of a message holds, if it does.
fn held(db: &Db, Place { message, index }: Place) -> Result<Option<Stored>> {
    let id = db.one::<String>("SELECT file FROM holds WHERE message = ?1 AND idx = ?2", (message, index as i64))?;
    id.map_or(Ok(None), |id| Stored::find(db, &id))
}

/// The same, as a prompt names it.
pub fn name(db: &Db, place: Place) -> Result<Option<String>> {
    Ok(held(db, place)?.map(|file| file.name()))
}

/// The same, as an agent opens it.
pub fn path(tx: &Tx, place: Place) -> Result<Option<String>> {
    Ok(held(tx, place)?.map(|file| file.path(tx.app).to_string_lossy().into()))
}

/// A copy of a message holds what the message does.
pub fn hold_too(tx: &mut Tx, message: i64, copy: i64) -> Result<()> {
    let sql = "INSERT INTO holds (file, message, idx) SELECT file, ?2, idx FROM holds WHERE message = ?1";
    tx.execute(sql, (message, copy)).map(drop)
}

/// The files that `what` holds, a condition on the rows of `holds`.
pub fn all_held(db: &Db, what: &str, id: impl rusqlite::ToSql) -> Result<Vec<String>> {
    db.all(&format!("SELECT DISTINCT file FROM holds WHERE {what}"), [id], |row| row.get(0))
}

/// Something no longer holds these files. Those that nothing else does leave.
pub fn let_go(tx: &mut Tx, files: Vec<String>) -> Result<()> {
    for id in files {
        let unused = "DELETE FROM files WHERE id = ?1 AND until IS NULL
                      AND NOT EXISTS (SELECT 1 FROM holds WHERE file = files.id)";
        if tx.execute(unused, [&id])? > 0 {
            tx.then(move |app| erase(app, &id));
        }
    }
    Ok(())
}

/// Looks again at the files that were sent long ago.
pub fn review(tx: &mut Tx) -> Result<()> {
    let old = tx.all("SELECT id FROM files WHERE until <= ?1", [tx.now], |row| row.get(0))?;
    tx.execute("UPDATE files SET until = NULL WHERE until <= ?1", [tx.now])?;
    let_go(tx, old)?;
    match tx.one::<Time>("SELECT until FROM files WHERE until IS NOT NULL ORDER BY until LIMIT 1", [])? {
        Some(next) => timers::set(tx, &Timer::Files, next),
        None => Ok(()),
    }
}

/// Removes a file from the disk, unless it came back in the meantime.
fn erase(app: &'static App, id: &str) {
    let erased = app.write(|tx| {
        if Stored::find(tx, id)?.is_none() {
            fs::remove_dir_all(folder(app, id))?;
        }
        Ok(())
    });
    if let Err(error) = erased {
        log!("files: {id} could not be removed: {error:?}");
    }
}

/// Clears what a crash left: files that were still coming, and those the journal does not know.
pub fn start(app: &'static App) {
    let _ = fs::remove_dir_all(incoming::folder(app));
    spawn_blocking(move || {
        for entry in fs::read_dir(app.dir.join("files")).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if app.read(|view| Stored::find(view, &id)).is_ok_and(|known| known.is_none()) {
                erase(app, &id);
            }
        }
    });
}

/// The files of a prompt as a client has them when it writes one. It has only the name of one that is too large, or gone.
pub fn give_back(app: &App, db: &Db, files: Vec<Attachment>) -> Result<Vec<Attachment>> {
    let whole = |file: Attachment| {
        let stored = Stored::named(db, &file.data)?;
        let data = if stored.bytes() > LARGEST { None } else { encoded(&stored.path(app)).ok() };
        Ok(Attachment { data: data.unwrap_or(file.data), ..file })
    };
    files.into_iter().map(whole).collect()
}

/// The files of a prompt as its agent gets them.
pub fn for_agent(app: &App, db: &Db, files: Vec<Attachment>) -> Result<Vec<agents::Attachment>> {
    let given = |Attachment { kind, mime_type, data, name }| {
        let file = Stored::named(db, &data)?;
        let path = file.path(app).to_string_lossy().into_owned();
        Ok(match kind {
            Kind::Image => agents::Attachment::Image { mime_type, path, data: String::new() },
            Kind::File => agents::Attachment::File { mime_type, path, name, bytes: file.bytes() },
        })
    };
    files.into_iter().map(given).collect()
}

/// Reads the images an agent is about to be given. The journal has only their paths.
pub fn load(files: &mut [agents::Attachment]) -> Result<()> {
    for file in files {
        if let agents::Attachment::Image { path, data, .. } = file {
            *data = encoded(Path::new(path))?;
        }
    }
    Ok(())
}

fn encoded(path: &Path) -> Result<String> {
    match fs::read(path) {
        Ok(bytes) => Ok(BASE64_STANDARD.encode(bytes)),
        Err(error) => Err(Error::NotFound(format!("{} cannot be read: {error}", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_is_measured_the_way_it_is_drawn() {
        let mut jpeg = Cursor::new(vec![]);
        DynamicImage::new_rgb8(40, 20).write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
        // The one field cameras write: which side is up.
        let exif = |side: u8| {
            let mut exif = b"\xff\xe1\0\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
            exif.extend([side, 0, 0, 0, 0, 0, 0]);
            exif
        };
        for (side, wanted) in [(1, (40, 20)), (3, (40, 20)), (6, (20, 40)), (8, (20, 40))] {
            let photo = [&jpeg.get_ref()[..2], &exif(side), &jpeg.get_ref()[2..]].concat();
            let path = std::env::temp_dir().join(format!("boite-photo-{}-{side}", std::process::id()));
            fs::write(&path, photo).unwrap();
            let (width, height, blur) = picture(&path).unwrap();
            fs::remove_file(&path).unwrap();
            assert_eq!((width, height), wanted, "side {side}");
            assert!(blur.unwrap().len() < 300);
        }
    }
}
