//! Files a client fetches over HTTP: a picture, a sound, anything that is not text. A ticket stands for one file and
//! one caller who was allowed to read it, for a few minutes.

use crate::{App, files, server::Body, store::Tx, token, words};
use bytes::Bytes;
use futures_util::stream;
use host::task::spawn_blocking;
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    HeaderMap, Response, StatusCode,
    body::Frame,
    header::{
        ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HeaderName,
        HeaderValue, RANGE, VARY, X_CONTENT_TYPE_OPTIONS,
    },
};
use std::{
    collections::HashMap,
    fs,
    io::{self, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};

/// Where tickets are taken.
pub const ROUTE: &str = "/file/";
const VALID: Duration = Duration::from_secs(10 * 60);
const CHUNK: u64 = 64 << 10;

pub type Tickets = HashMap<String, Ticket>;

#[derive(Clone)]
pub struct Ticket {
    file: Given,
    /// What the file was when somebody was allowed to read it: it opens no other one, and not what this one becomes.
    print: Option<Print>,
    /// It is good for as long as somebody asks.
    is_lasting: bool,
    until: Instant,
}

/// What a file is and how it was: where it really is, its identity, its size and its date.
#[derive(Clone, PartialEq)]
struct Print(PathBuf, [u64; 2], u64, Option<SystemTime>);

impl Print {
    fn of(path: &Path, file: &fs::File) -> io::Result<Self> {
        let found = file.metadata()?;
        if !found.is_file() {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        Ok(Self(host::real(path)?, host::identity_of(file)?, found.len(), found.modified().ok()))
    }

    /// The file at a path, open, with what it is.
    fn open(path: &Path) -> io::Result<(fs::File, Self)> {
        let real = host::real(path)?;
        let file = host::open_file(&real, false)?;
        let print = Self::of(&real, &file)?;
        Ok((file, print))
    }
}

/// What a ticket gives.
#[derive(Clone, PartialEq)]
pub struct Given {
    pub path: PathBuf,
    pub mime: String,
    /// What it is called once it is saved.
    pub name: String,
    /// A browser may keep it: it never changes, and its conversation is not one that leaves nothing behind.
    pub is_kept: bool,
}

/// The address of a file. It is new each time: a browser would show what the file was at the last one.
pub fn open(app: &'static App, path: PathBuf, mime: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let file = Given { path, mime: mime.into(), name, is_kept: false };
    let print = Print::open(&file.path).ok().map(|(_, print)| print);
    issue(&mut app.tickets.lock(), Ticket { file, print, is_lasting: false, until: Instant::now() })
}

/// The same for a file that somebody has just read: the address gives that one or none.
pub fn held(app: &'static App, path: PathBuf, name: &str, mime: &str, file: &fs::File) -> String {
    let print = Print::of(&path, file).ok();
    let file = Given { path, mime: mime.into(), name: name.into(), is_kept: false };
    issue(&mut app.tickets.lock(), Ticket { file, print, is_lasting: false, until: Instant::now() })
}

/// The address of a file that never changes: the one it has, for as long as somebody asks. A browser keeps what it
/// fetched there, and a player goes on.
pub fn lasting(app: &'static App, file: Given) -> String {
    let print = Print::open(&file.path).ok().map(|(_, print)| print);
    let mut tickets = app.tickets.lock();
    let now = Instant::now();
    let is_it = |ticket: &Ticket| ticket.until > now && ticket.file == file && ticket.print == print;
    match tickets.iter_mut().find(|(_, ticket)| is_it(ticket)) {
        Some((id, ticket)) => {
            ticket.until = now + VALID;
            format!("{ROUTE}{id}")
        }
        None => issue(&mut tickets, Ticket { file, print, is_lasting: true, until: now }),
    }
}

/// The address of a file for somebody who may hold one, which is good for longer then.
pub fn renewed(app: &'static App, file: Given, held: Option<&str>) -> String {
    let print = Print::open(&file.path).ok().map(|(_, print)| print);
    let mut tickets = app.tickets.lock();
    let now = Instant::now();
    match held.and_then(|id| Some((id, tickets.get_mut(id)?))) {
        Some((id, ticket)) if ticket.until > now && ticket.file == file && ticket.print == print => {
            ticket.until = now + VALID;
            format!("{ROUTE}{id}")
        }
        _ => issue(&mut tickets, Ticket { file, print, is_lasting: false, until: now }),
    }
}

fn issue(tickets: &mut Tickets, ticket: Ticket) -> String {
    let id = token::id::<32>("");
    let now = Instant::now();
    tickets.retain(|_, ticket| ticket.until > now);
    tickets.insert(id.clone(), Ticket { until: now + VALID, ..ticket });
    format!("{ROUTE}{id}")
}

/// Somebody was sent away: no address they had opens anything, from the moment they are told so.
pub fn forget_all(tx: &mut Tx) {
    let app = tx.app;
    tx.live(move |_| {
        app.tickets.lock().clear();
        app.blocks.lock().clear();
    });
}

/// No address opens a file of this folder any more. What Boite keeps itself stays.
pub fn forget_under(tx: &mut Tx, folder: &str) {
    let forget = |app: &App, folder: &Path| {
        let is_under = |print: &Print| print.0.starts_with(folder);
        app.tickets.lock().retain(|_, ticket| !ticket.print.as_ref().is_some_and(is_under));
    };
    let (app, folder) = (tx.app, PathBuf::from(folder));
    let written = folder.clone();
    tx.live(move |_| forget(app, &written));
    // Its disk may be slow to say where a link leads, and nothing else waits for that.
    tx.then(move |app| forget(app, &files::real(&folder)));
}

/// What a ticket that is still good stands for, open. One whose file is another by now is good for nothing.
pub async fn given(app: &'static App, id: &str) -> Option<(Given, fs::File)> {
    let ticket = {
        let mut tickets = app.tickets.lock();
        let ticket = tickets.get_mut(id).filter(|ticket| ticket.until > Instant::now())?;
        if ticket.is_lasting {
            ticket.until = Instant::now() + VALID;
        }
        ticket.clone()
    };
    let path = ticket.file.path.clone();
    let opened = spawn_blocking(move || Print::open(&path)).await.ok()?.ok();
    match opened.filter(|(_, print)| Some(print) == ticket.print.as_ref()) {
        Some((file, _)) => Some((ticket.file, file)),
        None => {
            app.tickets.lock().remove(id);
            None
        }
    }
}

/// The file of a ticket, or the bytes of it a player asks for. One that never changes stays with the browser.
pub async fn answer(app: &'static App, id: &str, headers: &HeaderMap) -> Option<Response<Body>> {
    let (Given { mime, name, is_kept, .. }, file) = given(app, id).await?;
    let saved = format!("attachment; filename*=UTF-8''{}", words::escaped(&name));
    let kept = if is_kept { "private, max-age=31536000, immutable" } else { "no-store" };
    let own = [(CONTENT_DISPOSITION, &*saved), (CACHE_CONTROL, kept), (VARY, "Origin")];
    stream_of(file.into(), &mime, headers, &own).await
}

/// A file as it is on the disk, or the bytes of it that these headers ask for, with some headers of its own.
pub async fn send(path: &Path, mime: &str, headers: &HeaderMap, own: &[(HeaderName, &str)]) -> Option<Response<Body>> {
    stream_of(File::open(path).await.ok()?, mime, headers, own).await
}

async fn stream_of(
    mut file: File,
    mime: &str,
    headers: &HeaderMap,
    own: &[(HeaderName, &str)],
) -> Option<Response<Body>> {
    let size = file.metadata().await.ok().filter(|metadata| metadata.is_file())?.len();
    let mut response = Response::new(Body::default());
    let asked = headers.get(RANGE).and_then(|range| range.to_str().ok()).and_then(|range| read_range(range, size));
    let range = asked.clone().unwrap_or(0..size);
    // A player asks for a range of an empty file too, which has none to give.
    if range.is_empty() && asked.is_some() {
        *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
        return Some(response);
    }
    let headers = response.headers_mut();
    // One of an old journal may be anything.
    let mime = HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    headers.insert(CONTENT_TYPE, mime);
    let mut set = |name, value: &str| headers.insert(name, HeaderValue::from_str(value).expect("ASCII"));
    set(CONTENT_LENGTH, &(range.end - range.start).to_string());
    set(ACCEPT_RANGES, "bytes");
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    for (name, value) in own {
        set(name.clone(), value);
    }
    if asked.is_some() {
        set(CONTENT_RANGE, &format!("bytes {}-{}/{size}", range.start, range.end - 1));
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    file.seek(SeekFrom::Start(range.start)).await.ok()?;
    let chunks = stream::try_unfold((file, range.end - range.start), async |(mut file, left)| {
        let mut chunk = vec![0; left.min(CHUNK) as usize];
        // A file that shrank ends early, and the client sees that it did.
        let read = file.read(&mut chunk).await?;
        chunk.truncate(read);
        Ok((read > 0).then(|| (Frame::data(Bytes::from(chunk)), (file, left - read as u64))))
    });
    *response.body_mut() = StreamBody::new(chunks).boxed_unsync();
    Some(response)
}

/// `bytes=0-99`, `bytes=100-` or `bytes=-100`. Empty when the file has no such bytes, nothing when it makes no sense.
fn read_range(range: &str, size: u64) -> Option<Range<u64>> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    match (start.parse::<u64>(), end.parse::<u64>()) {
        (Ok(start), Ok(end)) if start <= end => Some(start.min(size)..size.min(end.saturating_add(1))),
        (Ok(start), Err(_)) if end.is_empty() => Some(start.min(size)..size),
        (Err(_), Ok(last)) if start.is_empty() => Some(size.saturating_sub(last)..size),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::read_range;

    #[test]
    fn a_player_asks_for_some_bytes() {
        for (asked, given) in [
            ("bytes=0-3", Some(0..4)),
            ("bytes=8-", Some(8..10)),
            ("bytes=8-99", Some(8..10)),
            ("bytes=-3", Some(7..10)),
            ("bytes=20-", Some(10..10)),
            ("bytes=5-2", None),
            ("bytes=0-1,4-5", None),
        ] {
            assert_eq!(read_range(asked, 10), given, "{asked}");
        }
    }
}
