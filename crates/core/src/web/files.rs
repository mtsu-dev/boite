//! Files of the internet: those that go on where they stopped, those whose length nobody knows, and how each begins.

use super::open;
use crate::error::{self, refuse};
use anyhow::{Context, Result, anyhow, bail, ensure};
use http_body_util::BodyExt;
use hyper::{
    Request, Response, StatusCode, Uri,
    body::Incoming,
    header::{
        ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderName, HeaderValue, IF_RANGE,
        LAST_MODIFIED, LOCATION, RANGE,
    },
    http::uri::Scheme,
};
use std::{path::Path, time::Duration};
use tokio::{
    fs::{File, OpenOptions},
    io::{AsyncSeekExt, AsyncWriteExt, SeekFrom},
    time::{error::Elapsed, timeout},
};

/// How a download is going.
pub enum Heard<'a> {
    /// The file begins, or goes on. A server that names what it sends can be asked later for the rest of the very same.
    Begins(Option<&'a str>),
    /// This many bytes of it are there.
    Has(u64),
}

/// Goes on with a file from where it stopped, until it has the `whole` bytes that were announced. It has no time limit
/// but `silence`, which is how long a server may say nothing. `same` is what the server called the file last time: when
/// it is another one now, all of it comes again.
///
/// A refusal is final. After any other error the same call may get further.
pub async fn download(
    from: &str,
    to: &Path,
    whole: u64,
    silence: Duration,
    same: Option<&str>,
    mut heard: impl FnMut(Heard),
) -> error::Result<()> {
    // Windows does not let go of what is there in a file that is only added to.
    let mut file = OpenOptions::new().create(true).write(true).truncate(false).open(to).await?;
    let mut at = file.seek(SeekFrom::End(0)).await?;
    if at == whole {
        return Ok(());
    }
    let quiet = || anyhow!("no data for {} s", silence.as_secs());
    let dropped = |error: anyhow::Error| {
        if error.is::<Elapsed>() { quiet() } else { anyhow!("the connection dropped ({error:#})") }
    };
    let same = same.filter(|_| at > 0).map(|same| (IF_RANGE, same));
    let (_, answer) = rest(from, at, silence, same).await.map_err(dropped)?;
    let header = |name| answer.headers().get(name).and_then(|value: &HeaderValue| value.to_str().ok());
    match answer.status() {
        StatusCode::PARTIAL_CONTENT => {
            let start = header(CONTENT_RANGE).and_then(|range| range.strip_prefix("bytes ")?.split('-').next());
            if start.and_then(|start| start.parse().ok()) != Some(at) {
                // The next try takes the whole file.
                file.set_len(0).await?;
                let start = start.unwrap_or("unknown");
                return Err(anyhow!("the server resumed at byte {start} instead of {at}").into());
            }
        }
        // From the start: the server does not go on from the middle, or has another file now.
        StatusCode::OK if at > 0 => {
            file.set_len(0).await?;
            at = file.seek(SeekFrom::Start(0)).await?;
        }
        StatusCode::OK => {}
        status @ (StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS) => {
            return Err(anyhow!("the server answered {status}").into());
        }
        status if status.is_server_error() => return Err(anyhow!("the server answered {status}").into()),
        status => return Err(error::Error::Unavailable(format!("{from} answered {status}"))),
    }
    if let Some(length) = header(CONTENT_LENGTH).and_then(|length| length.parse::<u64>().ok())
        && at + length != whole
        && header(CONTENT_ENCODING).is_none()
    {
        refuse!("{from} is {} bytes, the descriptor expected {whole}", at + length);
    }
    // One that is weak never matches.
    let named = header(ETAG).filter(|name| !name.starts_with("W/")).or_else(|| header(LAST_MODIFIED));
    heard(Heard::Begins(named));
    let mut body = answer.into_body();
    while let Some(frame) = timeout(silence, body.frame()).await.map_err(|_| quiet())? {
        let frame = frame.map_err(|error| dropped(error.into()))?;
        let Ok(bytes) = frame.into_data() else { continue };
        at += bytes.len() as u64;
        if at > whole {
            refuse!("{from} sent more than the {whole} bytes the descriptor expected");
        }
        file.write_all(&bytes).await?;
        // What was heard of is there, whenever the core stops.
        file.flush().await?;
        heard(Heard::Has(at));
    }
    if at < whole {
        refuse!("{from} is {at} bytes, the descriptor expected {whole}");
    }
    Ok(())
}

/// The whole of a file whose length nobody announced. It has no time limit but `silence`.
pub async fn fetch(from: &str, to: &Path, most: u64, silence: Duration) -> Result<()> {
    let quiet = || anyhow!("{from} sent nothing for {} s", silence.as_secs());
    let answer = rest(from, 0, silence, None).await;
    let (_, answer) = answer.map_err(|error| if error.is::<Elapsed>() { quiet() } else { error })?;
    ensure!(answer.status() == StatusCode::OK, "{from} answered {}", answer.status().as_str());
    let (mut file, mut body, mut length) = (File::create(to).await?, answer.into_body(), 0);
    while let Some(frame) = timeout(silence, body.frame()).await.map_err(|_| quiet())? {
        let Ok(bytes) = frame?.into_data() else { continue };
        length += bytes.len() as u64;
        ensure!(length <= most, "{from} is larger than {most} bytes");
        file.write_all(&bytes).await?;
    }
    Ok(file.flush().await?)
}

/// What there is at an address, wherever it leads, as soon as the server begins to answer.
pub async fn follow(from: &str, silence: Duration) -> Result<Response<Incoming>> {
    Ok(rest(from, 0, silence, None).await?.1)
}

/// Asks for a file from byte `at`, wherever its address leads. `more` is one more header. Also tells which server
/// answers.
pub(super) async fn rest(
    from: &str,
    at: u64,
    silence: Duration,
    more: Option<(HeaderName, &str)>,
) -> Result<(String, Response<Incoming>)> {
    let mut from: Uri = from.parse()?;
    for _ in 0..5 {
        let mut request = Request::get(&from).header(ACCEPT_ENCODING, "identity");
        if at > 0 {
            request = request.header(RANGE, format!("bytes={at}-"));
        }
        if let Some((name, value)) = &more {
            request = request.header(name, *value);
        }
        let request = request.body(vec![])?;
        let answer = timeout(silence, open(request)).await.context("the server says nothing")??;
        match answer.headers().get(LOCATION) {
            Some(next) if answer.status().is_redirection() => from = onward(from, next.to_str()?.parse()?)?,
            _ => return Ok((from.host().unwrap_or_default().into(), answer)),
        }
    }
    bail!("the address leads from one to another without end")
}

/// Where an address leads that a server gave for another one: it may leave out what stays the same. What came over a
/// line that nobody else reads is not fetched over an open one.
pub fn onward(from: Uri, next: Uri) -> Result<Uri> {
    let (from, mut next) = (from.into_parts(), next.into_parts());
    ensure!(from.scheme != Some(Scheme::HTTPS) || next.scheme != Some(Scheme::HTTP), "the link leads away from https");
    if next.authority.is_none() {
        (next.scheme, next.authority) = (from.scheme, from.authority);
    }
    Ok(Uri::from_parts(next)?)
}

/// How long the file at an address is, where its server says so, and its `first` bytes.
pub async fn begin(from: &str, first: usize, silence: Duration) -> error::Result<(Option<u64>, Vec<u8>)> {
    let (server, answer) = rest(from, 0, silence, None).await?;
    let header = |name| answer.headers().get(name).and_then(|value: &HeaderValue| value.to_str().ok());
    let whole = match answer.status() {
        StatusCode::OK => header(CONTENT_LENGTH),
        StatusCode::PARTIAL_CONTENT => header(CONTENT_RANGE).and_then(|range| range.rsplit('/').next()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            refuse!(
                { "says": "web-signin", "server": server, "status": answer.status().as_u16() },
                "{server} answers HTTP {}: the link needs a sign-in, which Boite does not send.",
                answer.status()
            )
        }
        status => {
            refuse!(
                { "says": "web-status", "server": server, "status": status.as_u16() },
                "{server} answers HTTP {status}."
            )
        }
    };
    let (whole, mut start) = (whole.and_then(|whole| whole.parse().ok()), vec![]);
    let mut body = answer.into_body();
    while start.len() < first
        && let Some(frame) = timeout(silence, body.frame()).await.context("the server went silent")?
    {
        start.extend_from_slice(frame.context("the server hung up")?.data_ref().map_or(&[], |bytes| bytes));
    }
    Ok((whole, start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use tokio::{io::AsyncReadExt, net::TcpListener};

    #[test]
    fn an_address_leads_on_but_never_out_of_https() {
        let leads =
            |from: &str, next: &str| onward(from.parse().unwrap(), next.parse().unwrap()).map(|to| to.to_string());
        assert_eq!(leads("https://a.test/one?x=1", "/two?y=2").unwrap(), "https://a.test/two?y=2");
        assert_eq!(leads("https://a.test/one", "https://b.test/two").unwrap(), "https://b.test/two");
        assert!(leads("https://a.test/one", "http://b.test/two").is_err());
    }

    #[tokio::test]
    async fn a_download_gives_up_on_a_silent_server_and_keeps_what_came() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let from = format!("http://{}/", server.local_addr().unwrap());
        let to = env::temp_dir().join(format!("boite-web-{}", std::process::id()));
        let talk = async {
            let (mut stream, _) = server.accept().await.unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf").await.unwrap();
            stream
        };
        let (_open, done) = tokio::join!(talk, download(&from, &to, 10, Duration::from_millis(200), None, |_| {}));
        assert_eq!(done.unwrap_err().into_anyhow().to_string(), "no data for 0 s");
        assert_eq!(std::fs::read(&to).unwrap(), b"half");
        // The next try asks for the rest only. A server that sends all of it is heard from the start.
        let talk = async {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut head = vec![];
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nfrom anew.").await.unwrap();
            String::from_utf8(head).unwrap()
        };
        let (head, done) = tokio::join!(talk, download(&from, &to, 10, Duration::from_secs(9), Some("it"), |_| {}));
        assert!(head.contains("bytes=4-") && head.contains("if-range: it") && done.is_ok(), "{head}");
        assert_eq!(std::fs::read(&to).unwrap(), b"from anew.");
        std::fs::remove_file(to).unwrap();
    }
}
