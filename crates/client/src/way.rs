//! The way of a phone to a core at an address that it was given, such as `https://name:port`: encrypted when that says so,
//! with those that the internet trusts as its witnesses.

use crate::first;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    sync::Arc,
    thread,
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

/// How long an address may take to answer.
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

/// Whether this address is of a network of the person's own.
pub fn is_near(at: IpAddr) -> bool {
    match at {
        IpAddr::V4(at) => {
            // The last is that of a private network over the internet, which has secrets of its own.
            let [first, second, ..] = at.octets();
            at.is_loopback() || at.is_private() || at.is_link_local() || first == 100 && second & 0xc0 == 64
        }
        IpAddr::V6(at) => at.is_loopback() || at.is_unique_local() || at.is_unicast_link_local(),
    }
}

/// The way to a machine, without a secret yet. One that stays without goes nowhere else, whatever its name leads to.
async fn reach(at: String, is_secret: bool) -> io::Result<tokio::net::TcpStream> {
    let places: Vec<SocketAddr> = lookup_host(at).await?.filter(|at| is_secret || is_near(at.ip())).collect();
    first::connect(places).await
}

pub async fn open(url: &str) -> io::Result<Box<dyn Speaks>> {
    timeout(ANSWERS, speaks(url)).await?
}

async fn speaks(url: &str) -> io::Result<Box<dyn Speaks>> {
    let (is_secret, name, at) = parts(url)?;
    let stream = reach(at, is_secret).await?;
    stream.set_nodelay(true)?;
    if !is_secret {
        return Ok(Box::new(stream));
    }
    Ok(Box::new(TlsConnector::from(config()?).connect(named(name)?, stream).await?))
}

/// The same for a thread that waits. That one may do so for a runtime of its own, which lets no other one in.
fn connects(at: String, is_secret: bool) -> io::Result<TcpStream> {
    let connects = move || {
        let runtime = runtime::Builder::new_current_thread().enable_all().build()?;
        let answers = async { timeout(ANSWERS, reach(at, is_secret)).await? };
        let stream = runtime.block_on(answers)?.into_std()?;
        stream.set_nonblocking(false)?;
        Ok(stream)
    };
    thread::Builder::new().spawn(connects)?.join().unwrap_or_else(|_| Err(ErrorKind::Other.into()))
}

/// The same for a thread that waits, and that gives up once nothing came for so long.
pub fn still(url: &str, silent: Duration) -> io::Result<Box<dyn Still>> {
    let (is_secret, name, at) = parts(url)?;
    let stream = connects(at, is_secret)?;
    stream.set_read_timeout(Some(silent))?;
    stream.set_write_timeout(Some(silent))?;
    if !is_secret {
        return Ok(Box::new(stream));
    }
    let secret = ClientConnection::new(config()?, named(name)?).map_err(io::Error::other)?;
    Ok(Box::new(StreamOwned::new(secret, stream)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A file is fetched by a thread that waits within a runtime, which panics when another one begins there.
    #[tokio::test]
    async fn a_thread_that_waits_reaches_a_machine_from_within_a_runtime() {
        let machine = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = machine.local_addr().unwrap();
        thread::spawn(move || machine.accept().unwrap().0.write_all(b"all of it"));
        let mut said = String::new();
        still(&format!("http://{at}"), ANSWERS).unwrap().read_to_string(&mut said).unwrap();
        assert_eq!(said, "all of it");
    }

    #[test]
    fn only_an_address_of_ones_own_network_is_near() {
        for near in ["127.0.0.1", "10.1.2.3", "192.168.1.4", "100.64.0.1", "::1", "fd00::1", "fe80::1"] {
            assert!(is_near(near.parse().unwrap()), "{near}");
        }
        for far in ["1.1.1.1", "100.128.0.1", "172.32.0.1", "2001:db8::1"] {
            assert!(!is_near(far.parse().unwrap()), "{far}");
        }
    }
}
