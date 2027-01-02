//! The files of the folder a conversation works in: listed, read and saved, and never one outside of it.

mod guest;
mod kinds;
pub mod place;
mod sides;

pub use guest::{Names, Reader, folder_for, refuse_project};
pub use kinds::mime;
pub use place::{Asked, a_file, a_folder, existing, folder, gone, inside, landing, plain, real, written};
pub use sides::{COMPARED, Side, compare, side};

use crate::{
    designs, edits,
    error::{Result, refuse},
    find, order,
    router::{Ctx, Routes},
    tickets, words,
};
use api::{
    ThreadId, Time,
    files::{
        ChangeDiff, Content, Fetched, FileContent, FileEntry, FileKind, FileParams, List, ListChanged, ListParams,
        Locate, Read, TAKEN, Write, WriteParams, Written,
    },
};
use base64::prelude::{BASE64_STANDARD, Engine};
use host::task::spawn_blocking;
use kinds::language;
use sides::{Letters, PROBE};
use std::{
    fs::{self, Metadata},
    io::{ErrorKind, Read as _, Write as _},
    path::Path,
    time::UNIX_EPOCH,
};

/// How many entries of a folder are listed.
const LISTED: usize = 2000;
/// How much of a text is shown.
const SHOWN: u64 = 2 << 20;
/// A PDF up to this size comes with its bytes, for its preview.
const PDF: u64 = 8 << 20;
/// What programs of Windows put in front of a text. Nobody is shown it, and a file that has it keeps it.
const MARK: &[u8] = "\u{feff}".as_bytes();

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, ListParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, reader| list(reader, cwd, &path))
    });
    routes.call::<Read, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, reader| read(ctx, reader, cwd, &path))
    });
    routes.call::<Write, _>(|ctx, WriteParams { thread_id, path, text, only_new }| {
        looking(ctx, thread_id, move |cwd, _| {
            let written = write(cwd, &path, &text, only_new)?;
            designs::look(ctx.app, thread_id);
            Ok(written)
        })
    });
    routes.call::<Locate, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd, _| {
            place::refuse_unreadable("files.locate path", &path)?;
            Ok(find::locate(cwd, &path))
        })
    });
    routes.call::<ListChanged, _>(|ctx, params| {
        looking(ctx, params.thread_id, move |cwd, reader| edits::changes(ctx.app, reader, params.thread_id, cwd))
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
    let (cwd, reader) = folder_for(ctx, thread).await?;
    spawn_blocking(move || look(&cwd, &reader)).await?
}

pub fn modified(metadata: &Metadata) -> Time {
    let since = metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    Time(since.map_or(0, |since| since.as_millis() as i64))
}

/// One folder, its folders first. A link is listed as a file: it is followed when somebody opens it.
fn list(reader: &Reader, cwd: &Path, path: &str) -> Result<Vec<FileEntry>> {
    let asked = Asked { what: "files.list path", path: if path.is_empty() { "." } else { path } };
    reader.may(&inside(cwd, asked)?.absolute)?;
    let (found, _) = a_folder(cwd, asked)?;
    let folder = match fs::read_dir(&found.absolute) {
        Ok(folder) => folder,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(asked.refused("cannot be read")),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Err(asked.refused("is no longer a directory"));
        }
        Err(error) => return Err(error.into()),
    };
    let mut entries: Vec<_> = folder
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (!entry.file_type().is_ok_and(|kind| kind.is_dir()), name.to_lowercase(), name, entry)
        })
        .collect();
    order::by(&mut entries, |a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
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
    let asked = Asked { what: "files.read path", path };
    reader.may(&inside(cwd, asked)?.absolute)?;
    let (found, metadata) = a_file(cwd, asked)?;
    let mut file = found.open(asked, false)?;
    let bytes = metadata.len();
    let name = found.relative.rsplit('/').next().unwrap_or_default();
    // A name that is all ending, such as `.md`, has none.
    let extension = words::extension(name.trim_start_matches('.'));
    let mime = mime(&extension);
    let start = |file: &mut fs::File, limit: u64| -> Result<Vec<u8>> {
        let mut start = vec![];
        file.take(limit).read_to_end(&mut start)?;
        Ok(start)
    };
    let fetched = |file: &fs::File, data| {
        let url = tickets::held(ctx.app, found.absolute.clone(), name, mime, file);
        Fetched { mime: mime.into(), url, data }
    };
    let content = match mime.split('/').next() {
        Some("image") => Content::Image(fetched(&file, None)),
        Some("video") => Content::Video(fetched(&file, None)),
        Some("audio") => Content::Audio(fetched(&file, None)),
        _ if mime == "application/pdf" => {
            let data = if bytes <= PDF { Some(start(&mut file, PDF)?) } else { None };
            let data = data.filter(|data| data.starts_with(b"%PDF-"));
            Content::Binary(fetched(&file, data.map(|data| BASE64_STANDARD.encode(data))))
        }
        _ => {
            let mut start = start(&mut file, SHOWN)?;
            if let Some(letters) = Letters::of(&start) {
                let truncated = bytes > SHOWN;
                // The end of a whole file is its own: a last byte that opens a letter is one that is not UTF-8.
                if truncated {
                    letters.cut(&mut start, SHOWN as usize);
                }
                let language = language(&extension).map(Into::into);
                let (text, lossy) = letters.read(start.strip_prefix(MARK).unwrap_or(&start));
                let url = (lossy || truncated).then(|| fetched(&file, None).url);
                Content::Text { text, truncated, language, lossy, url }
            } else {
                Content::Binary(fetched(&file, None))
            }
        }
    };
    Ok(FileContent { path: found.relative.clone(), bytes, modified_at: modified(&metadata), content })
}

/// Saves what a person edited. The file may be new, its folder may not.
fn write(cwd: &Path, path: &str, text: &str, only_new: bool) -> Result<Written> {
    let asked = Asked { what: "files.write path", path };
    let found = inside(cwd, asked)?;
    let is_there = || found.absolute.symlink_metadata().is_ok();
    let free = || {
        if only_new && is_there() {
            refuse!({ "what": asked.what, "path": path, TAKEN: true }, "files.write path already exists: {path}");
        }
        Ok(())
    };
    free()?;
    let mut letters = Letters::Utf8;
    let mut file = if is_there() {
        // The write would follow it and make a file wherever it leads.
        if !found.absolute.exists() {
            return Err(asked.refused("is a link to nothing"));
        }
        let found = a_file(cwd, asked)?.0;
        let mut start = vec![];
        // One that may be written and not read is saved without.
        if let Ok(file) = found.open(asked, false) {
            file.take(PROBE as u64).read_to_end(&mut start)?;
        }
        letters = Letters::of(&start).unwrap_or(letters);
        let mut file = found.open(asked, true)?;
        file.set_len(0)?;
        if start.starts_with(MARK) && !text.starts_with('\u{feff}') {
            file.write_all(MARK)?;
        }
        file
    } else {
        let (parent, name) = found.relative.rsplit_once('/').unwrap_or((".", &found.relative));
        a_folder(cwd, ("files.write path directory", parent))?
            .0
            .make(asked, name)
            .or_else(|error| free().and(Err(error)))?
    };
    if let Err(error) = file.write_all(&letters.write(text)) {
        refuse!({ "what": asked.what, "path": path }, "files.write path could not be saved: {path}: {error}");
    }
    let metadata = file.metadata()?;
    Ok(Written { bytes: metadata.len(), modified_at: modified(&metadata) })
}
