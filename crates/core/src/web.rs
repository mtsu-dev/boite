//! Requests to the internet and to the other machines of the owner. Nothing else in the core opens a connection to one.

mod files;
mod first;
mod proxy;

pub use files::{Heard, begin, download, fetch, follow, onward};

use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use files::rest;
use host::task::spawn_blocking;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    Request, Response, StatusCode, Uri,
    body::Incoming,
    client::conn::http1,
    header::{ACCEPT, CONTENT_LENGTH, HOST, HeaderValue, PROXY_AUTHORIZATION, USER_AGENT},
};
use hyper_util::rt::TokioIo;
use proxy::Proxy;
use std::{
    env,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    sync::OnceCell,
    time::timeout,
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

/// What another machine of the owner answers, or a server on this one, whatever its status.
pub async fn member(request: Request<Vec<u8>>, limit: Duration, largest: usize) -> Result<Response<Bytes>> {
    whole(dial(request, None), limit, largest).await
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
    answer.await.map_err(|late| anyhow!(late).context("it took too long")).flatten()
}

/// The text at an address.
pub async fn text(address: &str) -> Result<String> {
    let answer = send(Request::get(address).body(vec![])?).await?;
    ensure!(answer.status() == StatusCode::OK, "{address} answers {}", answer.status());
    Ok(String::from_utf8(answer.into_body().into())?)
}

/// The same, as soon as the server begins to answer. Whoever asks sets the time it may take.
pub async fn open(request: Request<Vec<u8>>) -> Result<Response<Incoming>> {
    open_at(request, None).await
}

/// The same, of a server that was looked up [before](public), wherever its name leads by now.
pub async fn open_at(request: Request<Vec<u8>>, at: Option<SocketAddr>) -> Result<Response<Incoming>> {
    let (request, to) = bare(request)?;
    // Tests stand in for the whole internet.
    if let Some(everything) = env::var("BOITE_WEB").ok().filter(|everything| !everything.is_empty()) {
        return ask(TcpStream::connect(everything).await?, request).await;
    }
    match proxy::to(&to, |name| env::var(name).ok()).filter(|_| at.is_none()) {
        Some(proxy) => by(proxy, &to, request).await,
        None => ask(connect(&to, at).await?, request).await,
    }
}

/// The answer of a server that this machine reaches by a proxy. What anybody can read is asked of the proxy itself.
async fn by(proxy: Proxy, to: &Uri, mut request: Request<Vec<u8>>) -> Result<Response<Incoming>> {
    let stream = connect(&proxy.at, None).await.context("the proxy of this machine cannot be reached")?;
    if to.scheme_str() != Some("http") {
        let way = proxy::pass(stream, to, proxy.key.as_ref()).await?;
        return ask(safe(to, way).await?, request).await;
    }
    *request.uri_mut() = to.clone();
    if let Some(key) = proxy.key {
        request.headers_mut().insert(PROXY_AUTHORIZATION, key);
    }
    ask(stream, request).await
}

/// The request as the server at its address reads it, and that address.
fn bare(mut request: Request<Vec<u8>>) -> Result<(Request<Vec<u8>>, Uri)> {
    let to = request.uri().clone();
    let host = to.host().context("an address has a host")?;
    let headers = request.headers_mut();
    headers.insert(HOST, HeaderValue::from_str(to.authority().map_or(host, |authority| authority.as_str()))?);
    // GitHub, Meta and many firewalls answer nobody who does not say what asks.
    headers.entry(USER_AGENT).or_insert(HeaderValue::from_static("Boite"));
    headers.entry(ACCEPT).or_insert(HeaderValue::from_static("*/*"));
    *request.uri_mut() = to.path_and_query().map_or_else(|| Ok(Uri::from_static("/")), |path| path.as_str().parse())?;
    Ok((request, to))
}

/// The answer of another machine of the owner, or of somebody else's, as it comes: from where its name leads, or `at`
/// the address that is known of it.
pub async fn dial(request: Request<Vec<u8>>, at: Option<SocketAddr>) -> Result<Response<Incoming>> {
    let (request, to) = bare(request)?;
    ask(connect(&to, at).await?, request).await
}

/// Something that bytes come from and go to.
pub trait Wire: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Wire for T {}

pub type Stream = Box<dyn Wire>;

/// Opens the way to a server, where its name leads or `at` the address that is known of it.
pub async fn connect(to: &Uri, at: Option<SocketAddr>) -> Result<Stream> {
    let host = to.host().context("an address has a host")?.trim_matches(['[', ']']);
    let is_plain = to.scheme_str() == Some("http");
    let stream = match at {
        Some(at) => TcpStream::connect(at).await?,
        None => {
            first::connect(lookup_host((host, to.port_u16().unwrap_or(if is_plain { 80 } else { 443 }))).await?).await?
        }
    };
    if is_plain {
        return Ok(Box::new(stream));
    }
    safe(to, stream).await
}

/// The same way, once the server has proved to be the one that is meant.
async fn safe(to: &Uri, way: impl Wire + 'static) -> Result<Stream> {
    let host = to.host().context("an address has a host")?.trim_matches(['[', ']']);
    let name = ServerName::try_from(host.to_string())?;
    Ok(Box::new(TlsConnector::from(trust().await?).connect(name, way).await?))
}

/// Where a server of the internet is. `None` when one of its addresses is that of a private network, which only
/// somebody who means harm gives to an outside name.
pub async fn public(host: &str, port: u16) -> Result<Option<SocketAddr>> {
    let all: Vec<_> = lookup_host((host.trim_matches(['[', ']']), port)).await?.collect();
    Ok(all.first().copied().filter(|_| all.iter().all(|at| is_public(at.ip()))))
}

/// Whether it is an address of the internet.
pub fn is_public(address: IpAddr) -> bool {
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
    host::task::spawn(connection);
    Ok(server.send_request(request.map(Full::<Bytes>::from)).await?)
}

/// A connection to another machine of the owner that is no HTTP any more once that one agreed. If it does not, the error
/// is what it says.
pub async fn become_stream(request: Request<Vec<u8>>, limit: Duration) -> Result<Stream> {
    let opened = timeout(limit, async {
        let (request, to) = bare(request)?;
        let stream = connect(&to, None).await?;
        let (mut server, connection) = http1::handshake(TokioIo::new(stream)).await?;
        host::task::spawn(connection.with_upgrades());
        let mut answer = server.send_request(request.map(Full::<Bytes>::from)).await?;
        if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
            return Ok(Box::new(TokioIo::new(hyper::upgrade::on(&mut answer).await?)) as Stream);
        }
        let status = answer.status();
        let body =
            Limited::new(answer.body_mut(), 4096).collect().await.map(|body| body.to_bytes()).unwrap_or_default();
        let said = serde_json::from_slice::<serde_json::Value>(&body).ok();
        let said = said.and_then(|said| Some(said.get("error")?.as_str()?.to_string()));
        bail!("{}", said.unwrap_or_else(|| status.to_string()))
    });
    opened.await.map_err(|late| anyhow!(late).context("it took too long")).flatten()
}

/// Mozilla's authorities, and those this machine trusts, read from its disk the first time. A new Windows has few: it
/// fetches one when a program has it check a server that needs it, and this one checks them itself.
#[expect(deprecated, reason = "it lacks post-quantum keys, and the other one takes a C toolchain")]
async fn trust() -> Result<Arc<ClientConfig>> {
    static TRUST: OnceCell<Arc<ClientConfig>> = OnceCell::const_new();
    let read = || async {
        let mut roots: RootCertStore = webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect();
        roots.add_parsable_certificates(spawn_blocking(rustls_native_certs::load_native_certs).await?.certs);
        roots.add_parsable_certificates(proxy::added(env::var_os("NODE_EXTRA_CA_CERTS").as_deref()));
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
}
