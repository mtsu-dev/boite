//! Requests to the internet. Nothing else in the core opens a connection to a machine that is not the owner's.

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request, Response, Uri,
    client::conn::http1,
    header::{HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use std::{env, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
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
const LARGEST: usize = 8 << 20;

/// What a server answers, whatever its status. An error names the server and nothing more of the address, for the rest
/// can hold a secret.
pub async fn send(request: Request<Vec<u8>>) -> Result<Response<Bytes>> {
    let server = request.uri().host().unwrap_or_default().to_string();
    let answer = timeout(LIMIT, exchange(request)).await;
    answer.map_err(|_| anyhow!("it took too long")).flatten().with_context(|| format!("no answer from {server}"))
}

async fn exchange(mut request: Request<Vec<u8>>) -> Result<Response<Bytes>> {
    let to = request.uri().clone();
    let host = to.host().context("an address has a host")?;
    request
        .headers_mut()
        .insert(HOST, HeaderValue::from_str(to.authority().map_or(host, |authority| authority.as_str()))?);
    *request.uri_mut() = to.path_and_query().map_or_else(|| Ok(Uri::from_static("/")), |path| path.as_str().parse())?;
    // Tests stand in for the whole internet.
    if let Ok(everything) = env::var("BOITE_WEB") {
        return ask(TcpStream::connect(everything).await?, request).await;
    }
    if to.scheme_str() == Some("http") {
        return ask(TcpStream::connect((host, to.port_u16().unwrap_or(80))).await?, request).await;
    }
    let stream = TcpStream::connect((host, to.port_u16().unwrap_or(443))).await?;
    let name = ServerName::try_from(host.to_string())?;
    ask(TlsConnector::from(trust().await?).connect(name, stream).await?, request).await
}

async fn ask(
    stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    request: Request<Vec<u8>>,
) -> Result<Response<Bytes>> {
    let (mut server, connection) = http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(connection);
    let (head, body) = server.send_request(request.map(Full::<Bytes>::from)).await?.into_parts();
    let body = Limited::new(body, LARGEST).collect().await.map_err(|error| anyhow!(error))?;
    Ok(Response::from_parts(head, body.to_bytes()))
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
