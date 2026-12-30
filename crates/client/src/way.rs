//! The way of a phone to a core at an address that it was given, such as `https://name:port`: encrypted when that says so,
//! with those that the internet trusts as its witnesses.

use crate::first;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::lookup_host,
    runtime,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, crypto::ring, pki_types::ServerName},
};

/// How long an address may take to answer a thread that waits for it.
const ANSWERS: Duration = Duration::from_secs(10);

pub trait Speaks: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Speaks for T {}

pub trait Still: Read + Write {}
impl<T: Read + Write> Still for T {}

/// Whether it is encrypted, the name of the machine, and that with its port.
fn parts(url: &str) -> io::Result<(bool, String, String)> {
    let strange = || io::Error::new(ErrorKind::InvalidInput, format!("{url} is not an address of a core"));
    let (scheme, rest) = url.split_once("://").ok_or_else(strange)?;
    let is_secret = match scheme {
        "https" => true,
        "http" => false,
        _ => return Err(strange()),
    };
    let host = rest.split('/').next().filter(|host| !host.is_empty()).ok_or_else(strange)?;
    let is_port = |port: &str| !port.is_empty() && port.bytes().all(|letter| letter.is_ascii_digit());
    let (name, at) = match host.rsplit_once(':').filter(|(_, port)| is_port(port)) {
        Some((name, _)) => (name, host.to_string()),
        None => (host, format!("{host}:{}", if is_secret { 443 } else { 80 })),
    };
    Ok((is_secret, name.trim_matches(['[', ']']).into(), at))
}

fn config() -> io::Result<Arc<ClientConfig>> {
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    #[expect(deprecated, reason = "it lacks post-quantum keys, and the other one takes a C toolchain")]
    let provider = ring::default_provider();
    let config = ClientConfig::builder_with_provider(provider.into());
    let config = config.with_safe_default_protocol_versions().map_err(io::Error::other)?;
    Ok(Arc::new(config.with_root_certificates(roots).with_no_client_auth()))
}

fn named(name: String) -> io::Result<ServerName<'static>> {
    ServerName::try_from(name).map_err(|error| io::Error::new(ErrorKind::InvalidInput, error))
}

pub async fn open(url: &str) -> io::Result<Box<dyn Speaks>> {
    let (is_secret, name, at) = parts(url)?;
    let stream = first::connect(lookup_host(at).await?).await?;
    stream.set_nodelay(true)?;
    if !is_secret {
        return Ok(Box::new(stream));
    }
    Ok(Box::new(TlsConnector::from(config()?).connect(named(name)?, stream).await?))
}

/// The same way without a secret yet, for a thread that waits.
fn connects(at: String) -> io::Result<TcpStream> {
    let runtime = runtime::Builder::new_current_thread().enable_all().build()?;
    let answers = async { timeout(ANSWERS, async { first::connect(lookup_host(at).await?).await }).await? };
    let stream = runtime.block_on(answers)?.into_std()?;
    stream.set_nonblocking(false)?;
    Ok(stream)
}

/// The same for a thread that waits, and that gives up once nothing came for so long.
pub fn still(url: &str, silent: Duration) -> io::Result<Box<dyn Still>> {
    let (is_secret, name, at) = parts(url)?;
    let stream = connects(at)?;
    stream.set_read_timeout(Some(silent))?;
    if !is_secret {
        return Ok(Box::new(stream));
    }
    let secret = ClientConnection::new(config()?, named(name)?).map_err(io::Error::other)?;
    Ok(Box::new(StreamOwned::new(secret, stream)))
}
