//! What is read from the internet for an update: two small descriptions, and the package.

use super::{Source, Why};
use serde::de::DeserializeOwned;
use std::{
    io::{self, Read},
    sync::Arc,
    time::Duration,
};
use ureq::{
    Agent, Body, Error, Timeout,
    http::{Response, StatusCode},
    tls::{RootCerts, TlsConfig},
};

const CONNECTS: Duration = Duration::from_secs(15);
/// How long it may say nothing. The whole of a package may take as long as it takes.
const SILENT: Duration = Duration::from_secs(30);
/// What describes a release holds its notes: one weighed 131 KB.
const DESCRIBES: u64 = 4 << 20;

pub struct Web(Agent);

/// The rest of a package, or all of it.
pub struct Rest {
    pub body: Box<dyn Read>,
    /// Where it begins.
    pub at: u64,
    /// How many bytes there are with what came before.
    pub total: Option<u64>,
    /// What the server calls it, to ask for the rest of the very same later.
    pub name: Option<String>,
}

impl Web {
    pub fn new(source: &Source) -> Self {
        #[expect(deprecated, reason = "it lacks post-quantum keys, and the other one takes a C toolchain")]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            // A test has its server on this machine, and nothing else is read in the open.
            .https_only(source.feed.starts_with("https://"))
            .http_status_as_error(false)
            .user_agent("Boite")
            .accept_encoding("identity")
            .timeout_connect(Some(CONNECTS))
            .timeout_per_read(Some(SILENT))
            .build();
        Self(config.into())
    }

    pub fn describes<T: DeserializeOwned>(&self, address: &str) -> Result<T, Why> {
        let mut answer = well(self.0.get(address).call().map_err(|error| away(&error))?)?;
        let text = answer.body_mut().with_config().limit(DESCRIBES).read_to_vec().map_err(|error| away(&error))?;
        serde_json::from_slice(&text).map_err(|error| Why::Odd(error.to_string()))
    }

    /// A package from byte `have`, when the server still has the one that it called `name`.
    pub fn package(&self, address: &str, have: u64, name: Option<&str>) -> Result<Rest, Why> {
        let mut request = self.0.get(address);
        if let Some(name) = name.filter(|_| have > 0) {
            request = request.header("Range", format!("bytes={have}-")).header("If-Range", name);
        }
        let answer = well(request.call().map_err(|error| away(&error))?)?;
        let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok());
        let mut at = 0;
        if answer.status() == StatusCode::PARTIAL_CONTENT {
            let range = header("content-range").and_then(|range| range.strip_prefix("bytes ")?.split('-').next());
            if range.and_then(|start| start.parse().ok()) != Some(have) {
                return Err(Why::Odd("another part of it came".into()));
            }
            at = have;
        }
        let length = header("content-length").and_then(|length| length.parse::<u64>().ok());
        // One that is weak names no bytes.
        let name = header("etag").filter(|name| !name.starts_with("W/")).map(String::from);
        let body = Box::new(answer.into_body().into_reader());
        Ok(Rest { body, at, total: length.map(|length| at + length), name })
    }
}

fn well(answer: Response<Body>) -> Result<Response<Body>, Why> {
    if answer.status().is_success() { Ok(answer) } else { Err(Why::Away(answer.status().to_string())) }
}

fn away(error: &Error) -> Why {
    if matches!(error, Error::Timeout(Timeout::PerRead)) { Why::Silent } else { Why::Away(error.to_string()) }
}

/// Why no more of a package comes.
pub fn stopped(error: &io::Error) -> Why {
    let is_late = error.get_ref().and_then(|inner| inner.downcast_ref::<Error>());
    match is_late {
        Some(Error::Timeout(_)) => Why::Silent,
        _ if error.kind() == io::ErrorKind::TimedOut => Why::Silent,
        _ => Why::Cut,
    }
}
