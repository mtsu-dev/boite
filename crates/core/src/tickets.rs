//! Files a client fetches over HTTP: a picture, a sound, anything that is not text. A ticket stands for one file and
//! one caller who was allowed to read it, for a few minutes.

use crate::{App, server::Body};
use bytes::Bytes;
use futures_util::stream;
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
    fmt::Write,
    fs,
    io::SeekFrom,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
    /// Where the file really was when somebody was allowed to read it.
    real: Option<PathBuf>,
    until: Instant,
}

/// What a ticket gives.
#[derive(Clone, PartialEq)]
pub struct Given {
    pub path: PathBuf,
    pub mime: String,
    /// What it is called once it is saved.
    pub name: String,
}

/// The address of a file. It is new each time: a browser would show what the file was at the last one.
pub fn open(app: &'static App, path: PathBuf, mime: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let file = Given { path, mime: mime.into(), name };
    issue(&mut app.tickets.lock(), file)
}

/// The address of a file that never changes: the one it has, for as long as somebody asks. A browser keeps what it
/// fetched there, and a player goes on.
pub fn lasting(app: &'static App, file: Given) -> String {
    let mut tickets = app.tickets.lock();
    let now = Instant::now();
    match tickets.iter_mut().find(|(_, ticket)| ticket.until > now && ticket.file == file) {
        Some((id, ticket)) => {
            ticket.until = now + VALID;
            format!("{ROUTE}{id}")
        }
        None => issue(&mut tickets, file),
    }
}

/// The address of a file for somebody who may hold one, which is good for longer then.
pub fn renewed(app: &'static App, file: Given, held: Option<&str>) -> String {
    let mut tickets = app.tickets.lock();
    let now = Instant::now();
    match held.and_then(|id| Some((id, tickets.get_mut(id)?))) {
        Some((id, ticket)) if ticket.until > now && ticket.file == file => {
            ticket.until = now + VALID;
            format!("{ROUTE}{id}")
        }
        _ => issue(&mut tickets, file),
    }
}

fn issue(tickets: &mut Tickets, file: Given) -> String {
    let id = String::from_utf8_lossy(&api::random::<32>("")).into_owned();
    let now = Instant::now();
    tickets.retain(|_, ticket| ticket.until > now);
    let real = fs::canonicalize(&file.path).ok();
    tickets.insert(id.clone(), Ticket { file, real, until: now + VALID });
    format!("{ROUTE}{id}")
}

/// What a ticket that is still good stands for.
pub async fn given(app: &App, id: &str) -> Option<Given> {
    let Ticket { file, real, .. } =
        app.tickets.lock().get(id).filter(|ticket| ticket.until > Instant::now()).cloned()?;
    // A folder on its way may be a link to somewhere else by now.
    (tokio::fs::canonicalize(&file.path).await.ok() == real).then_some(file)
}

/// The file of a ticket, or the bytes of it a player asks for.
pub async fn answer(app: &'static App, id: &str, headers: &HeaderMap) -> Option<Response<Body>> {
    let Given { path, mime, name } = given(app, id).await?;
    let saved = format!("attachment; filename*=UTF-8''{}", escaped(&name));
    let own = [(CONTENT_DISPOSITION, &*saved), (CACHE_CONTROL, "private, max-age=600"), (VARY, "Origin")];
    send(&path, &mime, headers, &own).await
}

/// A file as it is on the disk, or the bytes of it that these headers ask for, with some headers of its own.
pub async fn send(path: &Path, mime: &str, headers: &HeaderMap, own: &[(HeaderName, &str)]) -> Option<Response<Body>> {
    let mut file = File::open(path).await.ok()?;
    let size = file.metadata().await.ok().filter(|metadata| metadata.is_file())?.len();
    let mut response = Response::new(Body::default());
    let asked = headers.get(RANGE).and_then(|range| range.to_str().ok()).and_then(|range| read_range(range, size));
    let range = asked.clone().unwrap_or(0..size);
    if range.is_empty() && size > 0 {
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

/// A name as part of an address.
pub fn escaped(name: &str) -> String {
    name.bytes().fold(String::new(), |mut text, byte| {
        if byte.is_ascii_alphanumeric() || b"-._".contains(&byte) {
            text.push(byte.into());
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
        text
    })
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
