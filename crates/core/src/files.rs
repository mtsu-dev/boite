//! The files of the folder a conversation works in: listed, read and saved, and never one outside of it.

mod guest;
mod kinds;
pub mod place;
mod sides;

pub use guest::{Reader, refuse_project};
pub use kinds::mime;
pub use place::{existing, folder, gone, inside, outside};
pub use sides::{COMPARED, Side, compare, side};

use crate::{
    designs, edits,
    error::{Result, refuse},
    find,
    router::{Ctx, Routes},
    tickets,
};
use api::{
    ThreadId, Time,
    files::{
        ChangeDiff, Content, Fetched, FileContent, FileEntry, FileKind, FileParams, List, ListChanged, ListParams,
        Locate, Read, Write, WriteParams, Written,
    },
};
use base64::prelude::{BASE64_STANDARD, Engine};
use kinds::language;
use sides::{cut, is_binary};
use std::{
    fs::{self, Metadata},
    io::Read as _,
    path::Path,
    time::UNIX_EPOCH,
};
use tokio::task::spawn_blocking;

/// How many entries of a folder are listed.
const LISTED: usize = 2000;
/// How much of a text is shown.
const SHOWN: u64 = 2 << 20;
/// A PDF up to this size comes with its bytes, for its preview.
const PDF: u64 = 8 << 20;

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, ListParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, reader| list(reader, cwd, &path))
    });
    routes.call::<Read, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, reader| read(ctx, reader, cwd, &path))
    });
    routes.call::<Write, _>(|ctx, WriteParams { thread_id, path, text }| {
        looking(ctx, thread_id, move |cwd, _| {
            let written = write(cwd, &path, &text)?;
            designs::look(ctx.app, thread_id);
            Ok(written)
        })
    });
    routes.call::<Locate, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, _| Ok(find::locate(cwd, &path)))
    });
    routes.call::<ListChanged, _>(|ctx, params| {
        looking(ctx, params.thread_id, move |cwd, _| edits::changes(ctx.app, params.thread_id, cwd))
    });
    routes.call::<ChangeDiff, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, reader| edits::diff(ctx.app, reader, thread_id, cwd, &path))
    });
}

/// Looks at the disk for a conversation, away from what must not wait.
async fn looking<T: Send + 'static>(
    ctx: Ctx,
    thread: ThreadId,
    look: impl FnOnce(&Path, &Reader) -> Result<T> + Send + 'static,
) -> Result<T> {
    let cwd = folder(ctx.app, thread).await?;
    spawn_blocking(move || look(&cwd, &Reader::of(ctx, thread, &cwd)?)).await?
}

pub fn modified(metadata: &Metadata) -> Time {
    let since = metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    Time(since.map_or(0, |since| since.as_millis() as i64))
}

/// One folder, its folders first. A link is listed as a file: it is followed when somebody opens it.
fn list(reader: &Reader, cwd: &Path, path: &str) -> Result<Vec<FileEntry>> {
    reader.may(&inside(cwd, path)?.absolute)?;
    let (found, metadata) = existing(cwd, path)?;
    if !metadata.is_dir() {
        refuse!("{path} is not a folder.");
    }
    let mut entries: Vec<_> = fs::read_dir(&found.absolute)?
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (!entry.file_type().is_ok_and(|kind| kind.is_dir()), name.to_lowercase(), name, entry)
        })
        .collect();
    entries.sort_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
    entries.truncate(LISTED);
    let listed = entries.into_iter().map(|(is_file, _, name, entry)| {
        let metadata = entry.path().metadata().ok();
        FileEntry {
            path: if found.relative.is_empty() { name.clone() } else { format!("{}/{name}", found.relative) },
            name,
            kind: if is_file { FileKind::File } else { FileKind::Dir },
            bytes: metadata.as_ref().filter(|_| is_file).map(Metadata::len),
            modified_at: metadata.as_ref().map(modified).unwrap_or_default(),
        }
    });
    Ok(listed.collect())
}

fn read(ctx: Ctx, reader: &Reader, cwd: &Path, path: &str) -> Result<FileContent> {
    reader.may(&inside(cwd, path)?.absolute)?;
    let (found, metadata) = existing(cwd, path)?;
    if !metadata.is_file() {
        refuse!("{path} is not a file.");
    }
    let bytes = metadata.len();
    let extension = found.relative.rsplit_once('.').map_or("", |(_, extension)| extension).to_lowercase();
    let mime = mime(&extension);
    let start = |limit: u64| -> Result<Vec<u8>> {
        let mut start = vec![];
        fs::File::open(&found.absolute)?.take(limit).read_to_end(&mut start)?;
        Ok(start)
    };
    let fetched = |data| {
        let url = tickets::open(ctx.app, found.absolute.clone(), mime);
        Fetched { mime: mime.into(), url, data }
    };
    let content = match mime.split('/').next() {
        Some("image") => Content::Image(fetched(None)),
        Some("video") => Content::Video(fetched(None)),
        Some("audio") => Content::Audio(fetched(None)),
        _ if mime == "application/pdf" => {
            let data = if bytes <= PDF { Some(start(PDF)?).filter(|data| data.starts_with(b"%PDF-")) } else { None };
            Content::Binary(fetched(data.map(|data| BASE64_STANDARD.encode(data))))
        }
        _ => {
            let mut start = start(SHOWN)?;
            if is_binary(&start) {
                Content::Binary(fetched(None))
            } else {
                let truncated = bytes > SHOWN;
                cut(&mut start, SHOWN as usize);
                let language = language(&extension).map(Into::into);
                Content::Text { text: String::from_utf8_lossy(&start).into(), truncated, language }
            }
        }
    };
    Ok(FileContent { path: found.relative, bytes, modified_at: modified(&metadata), content })
}

/// Saves what a person edited. The file may be new, its folder may not.
fn write(cwd: &Path, path: &str, text: &str) -> Result<Written> {
    let mut found = inside(cwd, path)?;
    if found.absolute.symlink_metadata().is_ok() {
        let (real, metadata) = existing(cwd, path)?;
        if !metadata.is_file() {
            refuse!("{path} is not a file.");
        }
        found = real;
    } else if !found.absolute.parent().is_some_and(Path::is_dir) {
        refuse!("The folder of {path} does not exist.");
    }
    if let Err(error) = fs::write(&found.absolute, text) {
        refuse!("{path} could not be saved: {error}.");
    }
    Ok(Written { bytes: text.len() as u64, modified_at: modified(&fs::metadata(&found.absolute)?) })
}
