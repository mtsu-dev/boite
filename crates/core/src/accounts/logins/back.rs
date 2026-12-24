//! The address of this machine that a browser is sent back to after a sign-in. A phone cannot reach it, so the person
//! pastes it and it is called from here.

use hyper::http::{
    Uri,
    uri::{Authority, PathAndQuery},
};
use percent_encoding::percent_decode_str;
use std::{io, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

/// How long the agent has to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The `pasted` address, if it is the one that the `link` of the sign-in announced. Nothing else is ever called: any
/// client could otherwise make this machine ask for what it wants.
pub fn find(pasted: &str, link: Option<&str>) -> Result<Uri, String> {
    let Some(pasted) = here(pasted.trim()) else {
        return Err("paste the whole redirect URL the Google sign-in page came back to".into());
    };
    let Some(waits) = link.and_then(announced) else {
        return Err("this login has not printed a sign-in link with a redirect address yet".into());
    };
    if (port(&pasted), pasted.path()) == (port(&waits), waits.path()) {
        return Ok(pasted);
    }
    let [waits, pasted] = [&waits, &pasted].map(|uri| format!("{}{}", host(uri), uri.path()));
    Err(format!("this login listens on {waits}, not {pasted}"))
}

/// Where the link of a sign-in sends the browser afterwards.
fn announced(link: &str) -> Option<Uri> {
    let (_, query) = link.split_once('?')?;
    let named = |wanted: &str| {
        let mut parts = query.split(['&', '#']).filter_map(|part| part.split_once('='));
        parts.find(|(name, _)| *name == wanted).map(|(_, value)| value)
    };
    let address = named("redirect_uri").or_else(|| named("redirect_url"))?;
    here(&percent_decode_str(address).decode_utf8().ok()?)
}

/// An address of this very machine.
fn here(text: &str) -> Option<Uri> {
    let uri: Uri = text.parse().ok()?;
    let is_here = ["127.0.0.1", "localhost", "[::1]"].contains(&uri.host()?);
    (is_here && uri.scheme_str() == Some("http")).then_some(uri)
}

fn port(uri: &Uri) -> u16 {
    uri.port_u16().unwrap_or(80)
}

fn host(uri: &Uri) -> &str {
    uri.authority().map_or("", Authority::as_str)
}

/// Calls it once, and says what came of it. It follows nothing that the answer names.
pub async fn call(uri: Uri) -> String {
    let call = async {
        let name = uri.host().unwrap_or_default().trim_matches(['[', ']']);
        let mut stream = TcpStream::connect((name, port(&uri))).await?;
        let path = uri.path_and_query().map_or("/", PathAndQuery::as_str);
        let request = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", host(&uri));
        stream.write_all(request.as_bytes()).await?;
        let mut first = String::new();
        BufReader::new(stream).read_line(&mut first).await?;
        io::Result::Ok(first)
    };
    match timeout(PATIENCE, call).await {
        Ok(Ok(first)) => {
            format!("the sign-in response was delivered ({})", first.split(' ').nth(1).unwrap_or("no status").trim())
        }
        Ok(Err(error)) => format!("the sign-in response was not delivered: {error}"),
        Err(_) => "the sign-in response was not delivered: nobody answered".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_announced_address_is_called() {
        let link = "https://a.example/auth?client_id=1&redirect_uri=http%3A%2F%2F127.0.0.1%3A4100%2Fback&state=2";
        let back = find("http://localhost:4100/back?code=3", Some(link)).unwrap();
        assert_eq!(back, "http://localhost:4100/back?code=3");
        let refused = [
            ("http://127.0.0.1:4101/back?code=3", "listens on 127.0.0.1:4100/back, not 127.0.0.1:4101/back"),
            ("http://127.0.0.1:4100/else?code=3", "not 127.0.0.1:4100/else"),
            ("http://example.com/back?code=3", "paste the whole"),
            ("https://127.0.0.1:4100/back?code=3", "paste the whole"),
            ("http://127.0.0.1:4100/back?code=3\r\nX: 1", "paste the whole"),
            ("http://127.0.0.1.example.com:4100/back", "paste the whole"),
            ("3", "paste the whole"),
        ];
        for (pasted, why) in refused {
            assert!(find(pasted, Some(link)).unwrap_err().contains(why), "{pasted}");
        }
        let early = find("http://127.0.0.1:4100/back?code=3", Some("https://a.example/terms")).unwrap_err();
        assert!(early.contains("has not printed a sign-in link"), "{early}");
    }
}
