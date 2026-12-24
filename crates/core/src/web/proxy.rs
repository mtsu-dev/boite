//! The proxy of a network that lets nobody out by themselves. The variables that name it are those of curl.

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use hyper::{Uri, header::HeaderValue};
use percent_encoding::percent_decode_str;
use std::{ffi::OsStr, fs, net::IpAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject};

/// What a proxy may say before it opens the way.
const LONGEST: usize = 16 << 10;

#[derive(Debug, PartialEq)]
pub struct Proxy {
    pub at: Uri,
    /// Who we are to it, if it asks.
    pub key: Option<HeaderValue>,
}

/// The one that leads to a server, if this machine has to go by one.
pub fn to(server: &Uri, named: impl Fn(&str) -> Option<String>) -> Option<Proxy> {
    let host = server.host()?.trim_matches(['[', ']']).to_lowercase();
    let is_plain = server.scheme_str() == Some("http");
    let is_here = host == "localhost" || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback());
    let value = |name: &str| {
        let value = named(&name.to_lowercase()).filter(|value| !value.is_empty()).or_else(|| named(name))?;
        Some(value.trim().to_string()).filter(|value| !value.is_empty())
    };
    let port = server.port_u16().unwrap_or(if is_plain { 80 } else { 443 });
    if is_here || value("NO_PROXY").is_some_and(|all| is_among(&host, port, &all)) {
        return None;
    }
    read(&value(if is_plain { "HTTP_PROXY" } else { "HTTPS_PROXY" }).or_else(|| value("ALL_PROXY"))?)
}

fn is_among(host: &str, port: u16, all: &str) -> bool {
    all.to_lowercase().split([',', ' ']).filter(|one| !one.is_empty()).any(|one| {
        let (name, only) = match one.rsplit_once(':') {
            // An address of the new kind has more than one of them.
            Some((name, only)) if !name.contains(':') || name.ends_with(']') => (name, only.parse().ok()),
            _ => (one, None),
        };
        let name = name.trim_start_matches('*').trim_start_matches('.').trim_matches(['[', ']']);
        let is_below = || host.strip_suffix(name).is_some_and(|before| before.ends_with('.'));
        one == "*" || !name.is_empty() && only.is_none_or(|only: u16| only == port) && (host == name || is_below())
    })
}

/// Nothing here speaks to a proxy of another kind, such as SOCKS: who has only that goes without, as before.
fn read(value: &str) -> Option<Proxy> {
    let whole = if value.contains("://") { value.to_string() } else { format!("http://{value}") };
    let (scheme, rest) = whole.split_once("://")?;
    let rest = rest.split('/').next()?;
    let (who, place) = rest.rsplit_once('@').map_or((None, rest), |(who, place)| (Some(who), place));
    let at = format!("{scheme}://{place}/").parse::<Uri>().ok()?;
    let key = who.map(|who| {
        let (name, secret) = who.split_once(':').unwrap_or((who, ""));
        let [name, secret] = [name, secret].map(|part| percent_decode_str(part).collect::<Vec<_>>());
        let mut key =
            HeaderValue::from_str(&format!("Basic {}", BASE64_STANDARD.encode([&name[..], b":", &secret].concat())))?;
        key.set_sensitive(true);
        anyhow::Ok(key)
    });
    let key = key.transpose().ok()?;
    matches!(at.scheme_str(), Some("http" | "https")).then_some(Proxy { at, key })
}

/// The authorities of a network that reads what goes through its proxy. Those who came with the core of before named them
/// here, for it did not look at those of the machine.
pub fn added(file: Option<&OsStr>) -> Vec<CertificateDer<'static>> {
    let text = file.filter(|file| !file.is_empty()).and_then(|file| fs::read(file).ok()).unwrap_or_default();
    CertificateDer::pem_slice_iter(&text).flatten().collect()
}

/// Has a proxy open the way to a server, which nobody on it can then listen to.
pub async fn pass(mut stream: super::Stream, server: &Uri, key: Option<&HeaderValue>) -> Result<super::Stream> {
    let host = server.host().context("an address has a host")?;
    let to = format!("{host}:{}", server.port_u16().unwrap_or(443));
    let mut asked = format!("CONNECT {to} HTTP/1.1\r\nHost: {to}\r\n").into_bytes();
    if let Some(key) = key {
        asked.extend([b"Proxy-Authorization: ", key.as_bytes(), b"\r\n"].concat());
    }
    asked.extend(b"\r\n");
    stream.write_all(&asked).await?;
    stream.flush().await?;
    let mut said = vec![];
    // One at a time: what comes after is of the server.
    while !said.ends_with(b"\r\n\r\n") {
        ensure!(said.len() < LONGEST, "the proxy of this machine answers something else");
        said.push(stream.read_u8().await.context("the proxy of this machine hung up")?);
    }
    let line = String::from_utf8_lossy(&said).lines().next().unwrap_or_default().to_string();
    let status = line.split(' ').nth(1).unwrap_or_default();
    ensure!(status.starts_with('2'), "the proxy of this machine refuses the way to {host}: {status}");
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process};
    use tokio::io::duplex;
    use tokio_rustls::rustls::RootCertStore;

    const AUTHORITY: &str = "-----BEGIN CERTIFICATE-----
MIIBijCCATGgAwIBAgIUYOBIjP0aBxF5Xc4UiXbZG3e1/VMwCgYIKoZIzj0EAwIw
GjEYMBYGA1UEAwwPUHJveHkgb2YgYSB0ZXN0MCAXDTI2MTIyNDA1MDQ1MFoYDzIx
MjYxMTMwMDUwNDUwWjAaMRgwFgYDVQQDDA9Qcm94eSBvZiBhIHRlc3QwWTATBgcq
hkjOPQIBBggqhkjOPQMBBwNCAARk5CpXE5XbWU8qO22PUFeHAI5Yc20sY1ykaBOL
4qG2L+fw0BSNxnfg0ANVM7LrAkEU77hgFPqCG9RoyeXEZ4/Ho1MwUTAdBgNVHQ4E
FgQUFK+JNpSXRfePtd0XJOJGTnOtu1AwHwYDVR0jBBgwFoAUFK+JNpSXRfePtd0X
JOJGTnOtu1AwDwYDVR0TAQH/BAUwAwEB/zAKBggqhkjOPQQDAgNHADBEAiA97lyE
Qvl5qgN0x7RbKw8qD3zYkJib8ejdqyCykXBbLgIgFtmsiWdElRPRf70pCTkczTzo
/r9H9BiXic2N+75wil0=
-----END CERTIFICATE-----";

    fn at(server: &str, named: &[(&str, &str)]) -> Option<String> {
        let named = |name: &str| named.iter().find(|(it, _)| *it == name).map(|(_, value)| value.to_string());
        to(&server.parse().unwrap(), named).map(|proxy| proxy.at.to_string())
    }

    #[test]
    fn each_kind_of_address_has_its_proxy() {
        let both = [("HTTP_PROXY", "plain.test:1"), ("HTTPS_PROXY", "https://safe.test:2")];
        assert_eq!(at("http://a.test/x", &both).as_deref(), Some("http://plain.test:1/"));
        assert_eq!(at("https://a.test/x", &both).as_deref(), Some("https://safe.test:2/"));
        assert_eq!(at("https://a.test", &both[..1]), None);
        assert_eq!(at("https://a.test", &[("all_proxy", "any.test:3")]).as_deref(), Some("http://any.test:3/"));
        let small = [("https_proxy", "small.test"), ("HTTPS_PROXY", "large.test")];
        assert_eq!(at("https://a.test", &small).as_deref(), Some("http://small.test/"));
        for (server, value) in
            [("https://a.test", ""), ("https://a.test", "socks5://a.test:1"), ("https://[::1]:8", "b")]
        {
            assert_eq!(at(server, &[("HTTPS_PROXY", value)]), None, "{server} by {value:?}");
        }
    }

    #[test]
    fn some_servers_need_none() {
        let by = |server: &str, none: &str| at(server, &[("HTTPS_PROXY", "proxy.test"), ("NO_PROXY", none)]).is_some();
        for none in ["*", "a.test", "b.test, A.test", "a.test:443", ".test", "*.test", "test"] {
            assert!(!by("https://a.test/x", none), "{none}");
        }
        for none in ["", "b.test", "a.test:80", "t", "x.a.test"] {
            assert!(by("https://a.test/x", none), "{none}");
        }
        assert!(!by("https://[fd00::1]/", "fd00::1") && !by("https://10.0.0.1/", "10.0.0.1"));
    }

    #[test]
    fn the_authority_of_a_network_is_trusted() {
        let folder = env::temp_dir();
        let file = folder.join(format!("boite-network-{}.pem", process::id()));
        fs::write(&file, format!("Our network\n{AUTHORITY}\n{AUTHORITY}\n")).unwrap();
        let mut roots = RootCertStore::empty();
        assert_eq!(roots.add_parsable_certificates(added(Some(file.as_os_str()))), (2, 0));
        fs::remove_file(&file).unwrap();
        for none in [None, Some(OsStr::new("")), Some(folder.as_os_str())] {
            assert!(added(none).is_empty());
        }
    }

    #[tokio::test]
    async fn a_proxy_that_asks_who_we_are_is_told() {
        let named = |name: &str| (name == "HTTPS_PROXY").then(|| "http://me:a%40b@proxy.test:3128".to_string());
        let server: Uri = "https://a.test/secret".parse().unwrap();
        let Proxy { at, key } = to(&server, named).unwrap();
        assert_eq!(at, "http://proxy.test:3128/");
        for (answer, is_open) in [("200 Connection established", true), ("407 Who are you", false)] {
            let (ours, mut theirs) = duplex(1024);
            theirs.write_all(format!("HTTP/1.1 {answer}\r\nVia: a\r\n\r\nhello").as_bytes()).await.unwrap();
            let way = pass(Box::new(ours), &server, key.as_ref()).await;
            let mut asked = vec![0; 1024];
            let length = theirs.read(&mut asked).await.unwrap();
            let head = "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test:443\r\nProxy-Authorization: Basic bWU6YUBi\r\n\r\n";
            assert_eq!(String::from_utf8_lossy(&asked[..length]), head);
            let mut first = [0; 5];
            match way {
                Ok(mut way) => {
                    way.read_exact(&mut first).await.unwrap();
                    assert!(is_open && first == *b"hello");
                }
                Err(error) => assert!(!is_open && error.to_string().ends_with("the way to a.test: 407"), "{error}"),
            }
        }
    }
}
