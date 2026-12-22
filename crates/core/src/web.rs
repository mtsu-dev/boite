//! Requests to the internet and to the other machines of the owner. Nothing else in the core opens a connection to one.

use crate::error::{self, refuse};
use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request, Response, StatusCode, Uri,
    body::Incoming,
    client::conn::http1,
    header::{CONTENT_RANGE, HOST, HeaderValue, LOCATION, RANGE},
};
use hyper_util::rt::TokioIo;
use std::{env, path::Path, sync::Arc, time::Duration};
use tokio::{
    fs::OpenOptions,
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::OnceCell,
    task::spawn_blocking,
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

/// What another machine of the owner answers, whatever its status.
pub async fn member(request: Request<Vec<u8>>, limit: Duration, largest: usize) -> Result<Response<Bytes>> {
    whole(dial(request), limit, largest).await
}

async fn whole(
    answer: impl Future<Output = Result<Response<Incoming>>>,
    limit: Duration,
    largest: usize,
) -> Result<Response<Bytes>> {
    let answer = timeout(limit, async {
        let (head, body) = answer.await?.into_parts();
        let body = Limited::new(body, largest).collect().await.map_err(|error| anyhow!(error))?;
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

/// Goes on with a file from where it stopped, until it has the `whole` bytes that were announced. It has no time limit
/// but `silence`, which is how long a server may say nothing. `heard` is told how far it is.
///
/// A refusal is final. After any other error the same call may get further.
pub async fn download(
    from: &str,
    to: &Path,
    whole: u64,
    silence: Duration,
    mut heard: impl FnMut(u64),
) -> error::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(to).await?;
    let mut at = file.metadata().await?.len();
    if at == whole {
        return Ok(());
    }
    let (server, answer) = rest(from, at, silence).await?;
    let goes_on = |range: &HeaderValue| range.as_bytes().starts_with(format!("bytes {at}-").as_bytes());
    match answer.status() {
        StatusCode::PARTIAL_CONTENT if answer.headers().get(CONTENT_RANGE).is_some_and(goes_on) => {}
        // From the start again: the next bytes are the first ones.
        StatusCode::OK => {
            file.set_len(0).await?;
            at = 0;
        }
        StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
            file.set_len(0).await?;
            return Err(anyhow!("{server} does not go on from the middle").into());
        }
        status if status.is_client_error() => refuse!("{server} does not have it any more ({status})"),
        status => return Err(anyhow!("{server} answers {status}").into()),
    }
    let mut body = answer.into_body();
    while let Some(frame) = timeout(silence, body.frame()).await.context("the server went silent")? {
        let Ok(bytes) = frame?.into_data() else { continue };
        at += bytes.len() as u64;
        if at > whole {
            refuse!("{server} sends more than was announced");
        }
        file.write_all(&bytes).await?;
        // What was heard of is there, whenever the core stops.
        file.flush().await?;
        heard(at);
    }
    if at < whole {
        return Err(anyhow!("{server} hung up").into());
    }
    Ok(())
}

/// Asks for a file from byte `at`, wherever its address leads. Also tells which server answers.
async fn rest(from: &str, at: u64, silence: Duration) -> Result<(String, Response<Incoming>)> {
    let mut from: Uri = from.parse()?;
    for _ in 0..5 {
        let request = Request::get(&from).header(RANGE, format!("bytes={at}-")).body(vec![])?;
        let answer = timeout(silence, open(request)).await.context("the server says nothing")??;
        match answer.headers().get(LOCATION) {
            Some(next) if answer.status().is_redirection() => from = next.to_str()?.parse()?,
            _ => return Ok((from.host().unwrap_or_default().into(), answer)),
        }
    }
    bail!("the address leads from one to another without end")
}

async fn open(request: Request<Vec<u8>>) -> Result<Response<Incoming>> {
    // Tests stand in for the whole internet.
    if let Ok(everything) = env::var("BOITE_WEB") {
        return ask(TcpStream::connect(everything).await?, bare(request)?.0).await;
    }
    dial(request).await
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
    ask(connect(&to).await?, request).await
}

/// Something that bytes come from and go to.
pub trait Wire: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Wire for T {}

pub type Stream = Box<dyn Wire>;

pub async fn connect(to: &Uri) -> Result<Stream> {
    let host = to.host().context("an address has a host")?;
    if to.scheme_str() == Some("http") {
        return Ok(Box::new(TcpStream::connect((host, to.port_u16().unwrap_or(80))).await?));
    }
    let stream = TcpStream::connect((host, to.port_u16().unwrap_or(443))).await?;
    let name = ServerName::try_from(host.to_string())?;
    Ok(Box::new(TlsConnector::from(trust().await?).connect(name, stream).await?))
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
    use tokio::net::TcpListener;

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
        let (_open, done) = tokio::join!(talk, download(&from, &to, 10, Duration::from_millis(200), |_| {}));
        assert_eq!(done.unwrap_err().into_anyhow().to_string(), "the server went silent");
        assert_eq!(std::fs::read(&to).unwrap(), b"half");
        std::fs::remove_file(to).unwrap();
    }
}
