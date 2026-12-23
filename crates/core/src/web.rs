//! Requests to the internet and to the other machines of the owner. Nothing else in the core opens a connection to one.

use crate::error::{self, refuse};
use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    Request, Response, StatusCode, Uri,
    body::Incoming,
    client::conn::http1,
    header::{
        ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HOST, HeaderName, HeaderValue,
        IF_RANGE, LAST_MODIFIED, LOCATION, RANGE,
    },
    http::uri::Scheme,
};
use hyper_util::rt::TokioIo;
use std::{
    env,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    fs::{File, OpenOptions},
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::{TcpStream, lookup_host},
    sync::OnceCell,
    task::spawn_blocking,
    time::{error::Elapsed, timeout},
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName},
};

/// How long a request may take, and how much its answer may weigh.
const LIMIT: Duration = Duration::from_secs(10);
const LARGEST: usize = 32 << 20;

/// What a server answers, whatever its status. An error names the server and nothing more of the address, for the rest
/// can hold a secret.
pub async fn send(request: Request<Vec<u8>>) -> Result<Response<Bytes>> {
    let server = request.uri().host().unwrap_or_default().to_string();
    whole(open(request), LIMIT, LARGEST).await.with_context(|| format!("no answer from {server}"))
}

/// What another machine of the owner answers, whatever its status.
pub async fn member(request: Request<Vec<u8>>, limit: Duration, largest: usize) -> Result<Response<Bytes>> {
    whole(dial(request), limit, largest).await
}

/// The same as [`send`] for what is only read, wherever its address leads.
pub async fn read(address: &str) -> Result<Response<Bytes>> {
    let answer = async { Ok(rest(address, 0, LIMIT, None).await?.1) };
    whole(answer, LIMIT, LARGEST).await.with_context(|| format!("no answer from {address}"))
}

/// How many bytes there are at an address.
pub async fn length(address: &str) -> Result<u64> {
    let (server, answer) = rest(address, 0, LIMIT, None).await?;
    ensure!(answer.status() == StatusCode::OK, "{server} answers {}", answer.status());
    let length = answer.headers().get(CONTENT_LENGTH).and_then(|length| length.to_str().ok()?.parse().ok());
    length.with_context(|| format!("{server} does not say how much it sends"))
}

/// All of an answer, if it is no larger and takes no longer.
pub async fn whole(
    answer: impl Future<Output = Result<Response<Incoming>>>,
    limit: Duration,
    largest: usize,
) -> Result<Response<Bytes>> {
    let answer = timeout(limit, async {
        let (head, body) = answer.await?.into_parts();
        let body = Limited::new(body, largest).collect().await.map_err(|error| {
            // Boxed, nobody could tell it from the others.
            error.downcast::<LengthLimitError>().map_or_else(|error| anyhow!(error), |error| anyhow!(*error))
        })?;
        Ok(Response::from_parts(head, body.to_bytes()))
    });
    answer.await.map_err(|_| anyhow!("it took too long")).flatten()
}

/// The text at an address.
pub async fn text(address: &str) -> Result<String> {
    let answer = send(Request::get(address).body(vec![])?).await?;
    ensure!(answer.status() == StatusCode::OK, "{address} answers {}", answer.status());
    Ok(String::from_utf8(answer.into_body().into())?)
}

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
    let mut file = OpenOptions::new().create(true).append(true).open(to).await?;
    let mut at = file.metadata().await?.len();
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
            at = 0;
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

/// Asks for a file from byte `at`, wherever its address leads. `more` is one more header. Also tells which server
/// answers.
async fn rest(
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
fn onward(from: Uri, next: Uri) -> Result<Uri> {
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
            refuse!("{server} answers HTTP {}: the link needs a sign-in, which Boite does not send.", answer.status())
        }
        status => refuse!("{server} answers HTTP {status}."),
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

/// The same, as soon as the server begins to answer. Whoever asks sets the time it may take.
pub async fn open(request: Request<Vec<u8>>) -> Result<Response<Incoming>> {
    open_at(request, None).await
}

/// The same, of a server that was looked up [before](public), wherever its name leads by now.
pub async fn open_at(request: Request<Vec<u8>>, at: Option<SocketAddr>) -> Result<Response<Incoming>> {
    let (request, to) = bare(request)?;
    // Tests stand in for the whole internet.
    if let Ok(everything) = env::var("BOITE_WEB") {
        return ask(TcpStream::connect(everything).await?, request).await;
    }
    ask(connect(&to, at).await?, request).await
}

/// The request as the server at its address reads it, and that address.
fn bare(mut request: Request<Vec<u8>>) -> Result<(Request<Vec<u8>>, Uri)> {
    let to = request.uri().clone();
    let host = to.host().context("an address has a host")?;
    request
        .headers_mut()
        .insert(HOST, HeaderValue::from_str(to.authority().map_or(host, |authority| authority.as_str()))?);
    *request.uri_mut() = to.path_and_query().map_or_else(|| Ok(Uri::from_static("/")), |path| path.as_str().parse())?;
    Ok((request, to))
}

/// The answer of another machine of the owner, as it comes.
pub async fn dial(request: Request<Vec<u8>>) -> Result<Response<Incoming>> {
    let (request, to) = bare(request)?;
    ask(connect(&to, None).await?, request).await
}

/// Something that bytes come from and go to.
pub trait Wire: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Wire for T {}

pub type Stream = Box<dyn Wire>;

/// Opens the way to a server, where its name leads or `at` the address that is known of it.
pub async fn connect(to: &Uri, at: Option<SocketAddr>) -> Result<Stream> {
    let host = to.host().context("an address has a host")?;
    let is_plain = to.scheme_str() == Some("http");
    let stream = match at {
        Some(at) => TcpStream::connect(at).await?,
        None => TcpStream::connect((host, to.port_u16().unwrap_or(if is_plain { 80 } else { 443 }))).await?,
    };
    if is_plain {
        return Ok(Box::new(stream));
    }
    let name = ServerName::try_from(host.to_string())?;
    Ok(Box::new(TlsConnector::from(trust().await?).connect(name, stream).await?))
}

/// Where a server of the internet is. `None` when one of its addresses is that of a private network, which only
/// somebody who means harm gives to an outside name.
pub async fn public(host: &str, port: u16) -> Result<Option<SocketAddr>> {
    let all: Vec<_> = lookup_host((host.trim_matches(['[', ']']), port)).await?.collect();
    Ok(all.first().copied().filter(|_| all.iter().all(|at| is_public(at.ip()))))
}

fn is_public(address: IpAddr) -> bool {
    const PRIVATE: [([u8; 4], u32); 15] = [
        ([0, 0, 0, 0], 8),
        ([10, 0, 0, 0], 8),
        ([100, 64, 0, 0], 10),
        ([127, 0, 0, 0], 8),
        // Machines of Azure are told their secrets here.
        ([168, 63, 129, 16], 32),
        ([169, 254, 0, 0], 16),
        ([172, 16, 0, 0], 12),
        ([192, 0, 0, 0], 24),
        ([192, 0, 2, 0], 24),
        ([192, 88, 99, 0], 24),
        ([192, 168, 0, 0], 16),
        ([198, 18, 0, 0], 15),
        ([198, 51, 100, 0], 24),
        ([203, 0, 113, 0], 24),
        // To many at once, and what nobody was given.
        ([224, 0, 0, 0], 3),
    ];
    /// Of the addresses that begin with 2 or 3, those that lead into another network, or into none.
    const SPECIAL: [([u16; 2], u32); 4] =
        [([0x2001, 0], 23), ([0x2001, 0xdb8], 32), ([0x2002, 0], 16), ([0x3fff, 0], 20)];
    let is_in = |address: u32, from: u32, bits: u32| (address ^ from) >> (32 - bits) == 0;
    match address {
        IpAddr::V4(address) => {
            !PRIVATE.iter().any(|(from, bits)| is_in(address.to_bits(), u32::from_be_bytes(*from), *bits))
        }
        IpAddr::V6(address) => {
            let [first, second, ..] = address.segments();
            let start = |[first, second]: [u16; 2]| u32::from(first) << 16 | u32::from(second);
            let start_of_it = start([first, second]);
            is_in(start_of_it, 0x2000_0000, 3)
                && !SPECIAL.iter().any(|(from, bits)| is_in(start_of_it, start(*from), *bits))
        }
    }
}

async fn ask(
    stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    request: Request<Vec<u8>>,
) -> Result<Response<Incoming>> {
    let (mut server, connection) = http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(connection);
    Ok(server.send_request(request.map(Full::<Bytes>::from)).await?)
}

/// The authorities this machine trusts, read from its disk the first time.
#[expect(deprecated, reason = "it lacks post-quantum keys, and the other one takes a C toolchain")]
async fn trust() -> Result<Arc<ClientConfig>> {
    static TRUST: OnceCell<Arc<ClientConfig>> = OnceCell::const_new();
    let read = || async {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(spawn_blocking(rustls_native_certs::load_native_certs).await?.certs);
        let config = ClientConfig::builder_with_provider(ring::default_provider().into())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        anyhow::Ok(Arc::new(config))
    };
    TRUST.get_or_try_init(read).await.cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::AsyncReadExt, net::TcpListener};

    #[test]
    fn a_private_address_is_told_from_a_public_one() {
        let public = ["8.8.8.8", "172.32.0.1", "100.128.0.1", "168.63.129.17", "2606:4700::1111", "2001:200::1"];
        let private = [
            "127.0.0.1",
            "10.1.2.3",
            "172.31.255.255",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "168.63.129.16",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::ffff:8.8.8.8",
            "fd00::1",
            "fe80::1",
            "2001:db8::1",
            "2002:7f00:1::",
        ];
        for (all, is) in [(&public[..], true), (&private[..], false)] {
            all.iter().for_each(|one| assert_eq!(is_public(one.parse().unwrap()), is, "{one}"));
        }
    }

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
