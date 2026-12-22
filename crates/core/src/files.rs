//! The files of the folder a conversation works in: listed, read and saved, and never one outside of it.

use crate::{
    App, designs, edits,
    error::{Error, Result, refuse},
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
    git::{GitChangeStatus, GitDiff},
};
use serde_json::json;
use std::{
    env, fs,
    fs::Metadata,
    io::{self, ErrorKind, Read as _},
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};
use tokio::task::spawn_blocking;

/// How many entries of a folder are listed.
const LISTED: usize = 2000;
/// How much of a text is shown, and how much of one side of a comparison.
const SHOWN: u64 = 2 << 20;
const COMPARED_SHOWN: usize = 1 << 20;
/// What is too large to be compared at all.
pub const COMPARED: u64 = 16 << 20;
/// A PDF up to this size comes with its bytes, for its preview.
const PDF: u64 = 8 << 20;
/// Where a text would have no zero byte.
const PROBE: usize = 8 << 10;

/// Folders of the home folder that hold logins and keys. A paired device reads nothing there.
const LOGINS: &[&str] = &[
    ".aws",
    ".azure",
    ".cargo",
    ".claude",
    ".claude.json",
    ".codex",
    ".config/gcloud",
    ".config/gh",
    ".copilot",
    ".cursor",
    ".docker",
    ".gemini",
    ".git-credentials",
    ".gnupg",
    ".grok",
    ".kimi",
    ".kube",
    ".local/share",
    ".netrc",
    ".npmrc",
    ".pi",
    ".qwen",
    ".ssh",
    "AppData",
    "Library",
];

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, ListParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd| list(ctx, cwd, &path))
    });
    routes.call::<Read, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd| read(ctx, cwd, &path))
    });
    routes.call::<Write, _>(|ctx, WriteParams { thread_id, path, text }| {
        looking(ctx, thread_id, move |cwd| {
            let written = write(cwd, &path, &text)?;
            designs::look(ctx.app, thread_id);
            Ok(written)
        })
    });
    routes.call::<Locate, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd| Ok(find::locate(cwd, &path)))
    });
    routes.call::<ListChanged, _>(|ctx, params| {
        looking(ctx, params.thread_id, move |cwd| edits::changes(ctx.app, params.thread_id, cwd))
    });
    routes.call::<ChangeDiff, _>(|ctx, FileParams { thread_id, path }| {
        looking(ctx, thread_id, move |cwd| edits::diff(ctx, thread_id, cwd, &path))
    });
}

/// Looks at the disk for a conversation, away from what must not wait.
async fn looking<T: Send + 'static>(
    ctx: Ctx,
    thread: ThreadId,
    look: impl FnOnce(&Path) -> Result<T> + Send + 'static,
) -> Result<T> {
    let cwd = folder(ctx.app, thread).await?;
    spawn_blocking(move || look(&cwd)).await?
}

/// The folder a conversation works in, or why there is none.
pub async fn folder(app: &'static App, thread: ThreadId) -> Result<PathBuf> {
    let cwd = app.read(|view| view.one::<String>("SELECT data ->> 'cwd' FROM threads WHERE id = ?1", [thread]))?;
    let cwd = PathBuf::from(cwd.ok_or_else(|| Error::missing("conversation", thread))?);
    if tokio::fs::metadata(&cwd).await.is_ok_and(|found| found.is_dir()) {
        return Ok(cwd);
    }
    let data = json!({ "reason": "cwd-gone", "field": "cwd", "threadId": thread, "cwd": cwd, "expected": "an existing folder" });
    Err(Error::Because(gone(&cwd), data))
}

pub fn gone(cwd: &Path) -> String {
    format!("The folder {} this conversation works in is gone: it was removed, moved or renamed.", cwd.display())
}

pub struct Found {
    pub absolute: PathBuf,
    /// From the folder, with `/`. Empty for the folder itself.
    pub relative: String,
}

/// Where a path of a client leads, whether something is there or not. Links on the way must stay inside too.
pub fn inside(cwd: &Path, path: &str) -> Result<Found> {
    let mut parts: Vec<PathBuf> = vec![];
    let asked = Path::new(path);
    // A program that runs in the folder may know it by where its links lead.
    let real = cwd.canonicalize().unwrap_or_default();
    let rest = asked.strip_prefix(cwd).or_else(|_| asked.strip_prefix(real)).unwrap_or(asked);
    for part in rest.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) if !path.contains('\0') => parts.push(name.into()),
            Component::ParentDir if parts.pop().is_some() => {}
            _ => refuse!("{path} is outside the folder of this conversation."),
        }
    }
    let absolute = parts.iter().fold(cwd.to_path_buf(), |folder, part| folder.join(part));
    let real = absolute.ancestors().skip(1).find_map(|folder| folder.canonicalize().ok());
    if !parts.is_empty() && !real.is_some_and(|real| cwd.canonicalize().is_ok_and(|cwd| real.starts_with(cwd))) {
        refuse!("{path} leads outside the folder of this conversation.");
    }
    let relative = parts.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
    Ok(Found { absolute, relative })
}

/// The same for something that has to be there: a link is followed, and may not lead out.
pub fn existing(cwd: &Path, path: &str) -> Result<(Found, Metadata)> {
    let found = inside(cwd, path)?;
    let real = match found.absolute.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => refuse!("{path} cannot be read."),
        Err(_) => refuse!("There is no {path} in the folder of this conversation."),
    };
    if !real.starts_with(cwd.canonicalize()?) {
        refuse!("{path} leads outside the folder of this conversation.");
    }
    let metadata = fs::metadata(&real)?;
    Ok((Found { absolute: real, ..found }, metadata))
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.into())
}

/// The folders that hold logins and keys: those of the person's programs, and ours.
fn logins(app: &App) -> impl Iterator<Item = PathBuf> {
    let home = env::home_dir().unwrap_or_default();
    LOGINS.iter().map(move |login| real(&home.join(login))).chain([real(&app.dir)])
}

/// Whether a folder is in one that holds logins, or has one in it.
pub fn holds_logins(app: &App, folder: &Path) -> bool {
    let folder = real(folder);
    logins(app).any(|login| folder.starts_with(&login) || login.starts_with(&folder))
}

/// Whether the caller may have a file. A paired device reads no login of the person, wherever a project was added.
pub fn allowed(ctx: Ctx, path: &Path) -> Result<()> {
    if ctx.caller.is_guest() && logins(ctx.app).any(|login| real(path).starts_with(login)) {
        refuse!(
            "A paired device does not read {}: it may hold a login. Open it on the machine itself.",
            path.display()
        );
    }
    Ok(())
}

pub fn modified(metadata: &Metadata) -> Time {
    let since = metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    Time(since.map_or(0, |since| since.as_millis() as i64))
}

/// One folder, its folders first. A link is listed as a file: it is followed when somebody opens it.
fn list(ctx: Ctx, cwd: &Path, path: &str) -> Result<Vec<FileEntry>> {
    let (found, metadata) = existing(cwd, path)?;
    if !metadata.is_dir() {
        refuse!("{path} is not a folder.");
    }
    allowed(ctx, &found.absolute)?;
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

fn read(ctx: Ctx, cwd: &Path, path: &str) -> Result<FileContent> {
    let (found, metadata) = existing(cwd, path)?;
    if !metadata.is_file() {
        refuse!("{path} is not a file.");
    }
    allowed(ctx, &found.absolute)?;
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
            Content::Binary(fetched(data.map(|data| base64(&data))))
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

/// One side of a comparison.
pub enum Side {
    None,
    Large,
    Some(Vec<u8>),
}

/// A file as it is on disk. Of a link, where it leads: following it could show a file from elsewhere.
pub fn side(path: &Path) -> Result<Side> {
    let read = || -> io::Result<Side> {
        let metadata = path.symlink_metadata()?;
        if metadata.is_symlink() {
            return Ok(Side::Some(path.read_link()?.to_string_lossy().as_bytes().to_vec()));
        }
        Ok(match metadata.len() {
            _ if !metadata.is_file() => Side::None,
            0..=COMPARED => Side::Some(fs::read(path)?),
            _ => Side::Large,
        })
    };
    match read() {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Side::None),
        Err(error) => refuse!("{} cannot be read: {error}.", path.display()),
        Ok(side) => Ok(side),
    }
}

pub fn compare(path: String, old_path: Option<String>, status: GitChangeStatus, old: Side, new: Side) -> GitDiff {
    let [old, new] = [old, new].map(|side| if let Side::Some(bytes) = side { Some(bytes) } else { None });
    let binary = [&old, &new].into_iter().flatten().any(|bytes| is_binary(bytes));
    let mut truncated = false;
    let [old_text, new_text] = [old, new].map(|bytes| {
        let mut bytes = bytes.filter(|_| !binary)?;
        if bytes.len() > COMPARED_SHOWN {
            truncated = true;
            cut(&mut bytes, COMPARED_SHOWN);
        }
        Some(String::from_utf8_lossy(&bytes).into())
    });
    GitDiff { path, old_path, status, old_text, new_text, binary, truncated }
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(PROBE)].contains(&0)
}

/// Shortens a text to `most` bytes, never in the middle of a letter.
fn cut(text: &mut Vec<u8>, most: usize) {
    text.truncate(most);
    if let Err(error) = str::from_utf8(text)
        && error.error_len().is_none()
    {
        text.truncate(error.valid_up_to());
    }
}

pub fn mime(extension: &str) -> &'static str {
    match extension {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "m4v" => "video/x-m4v",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn language(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "ts" => "typescript",
        "tsx" => "tsx",
        "js" => "javascript",
        "jsx" => "jsx",
        "json" => "json",
        "md" => "markdown",
        "svelte" => "svelte",
        "rs" => "rust",
        "py" => "python",
        "go" => "go",
        "css" => "css",
        "html" => "html",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "sh" => "shell",
        "ps1" => "powershell",
        "sql" => "sql",
        "c" | "h" => "c",
        "cpp" => "cpp",
        "java" => "java",
        "kt" => "kotlin",
        "rb" => "ruby",
        "php" => "php",
        "xml" => "xml",
        "txt" => "plaintext",
        _ => return None,
    })
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = three.iter().fold(0, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for place in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * place)) as usize & 63];
            text.push(if place > three.len() { '=' } else { letter.into() });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_written_in_base64() {
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|text| base64(text.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn a_cut_text_ends_with_a_whole_letter() {
        for (text, most, kept) in
            [("abc", 9, "abc"), ("abc", 2, "ab"), ("aé", 2, "a"), ("aéb", 3, "aé"), ("a😀", 4, "a")]
        {
            let mut bytes = text.as_bytes().to_vec();
            cut(&mut bytes, most);
            assert_eq!(str::from_utf8(&bytes).unwrap(), kept, "{text} at {most}");
        }
    }
}
