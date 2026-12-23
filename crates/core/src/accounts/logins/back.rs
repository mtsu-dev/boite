//! The address of this machine that a browser is sent back to after a sign-in. A phone cannot reach it, so the person
//! pastes it and it is called from here.

use crate::error::{Result, refuse};
use api::{DONE, Done};
use std::time::Duration;
use tokio::{io::AsyncWriteExt, net::TcpStream, time::timeout};

/// Calls it, if it is the one that the `link` of the sign-in announced.
pub async fn call(pasted: &str, link: &str) -> Result<Done> {
    let Some((address, path)) = split(pasted, link) else {
        refuse!("Paste the whole address that the browser came back to after the sign-in.");
    };
    let call = async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes()).await?;
        // It has read the request once it answers anything.
        stream.readable().await
    };
    match timeout(Duration::from_secs(10), call).await {
        Ok(Ok(())) => Ok(DONE),
        _ => refuse!("The sign-in no longer waits at {address}. Start it again."),
    }
}

/// Splits an address of this machine that a browser was sent back to, if it is the one the link of the sign-in
/// announced. Nothing else is ever called.
fn split<'a>(pasted: &'a str, link: &str) -> Option<(&'a str, &'a str)> {
    let rest = pasted.strip_prefix("http://")?;
    let (address, path) = rest.split_at(rest.find('/')?);
    let is_here = ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|here| address.starts_with(here));
    let route = pasted.split(['?', '#']).next()?;
    let written = route.replace(':', "%3A").replace('/', "%2F");
    let announced = link.split(['?', '&']).filter_map(|part| part.split_once('='));
    let mut announced = announced.filter(|(name, _)| matches!(*name, "redirect_uri" | "redirect_url"));
    let is_it = announced.any(|(_, value)| value == route || value.eq_ignore_ascii_case(&written));
    let is_line = !pasted.contains(|letter: char| letter.is_whitespace() || letter.is_control());
    (is_here && is_it && is_line).then_some((address, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_announced_address_is_called() {
        let link = "https://a.example/auth?client_id=1&redirect_uri=http%3A%2F%2F127.0.0.1%3A4100%2Fback&state=2";
        assert_eq!(split("http://127.0.0.1:4100/back?code=3", link), Some(("127.0.0.1:4100", "/back?code=3")));
        for other in [
            "http://127.0.0.1:4101/back?code=3",
            "http://127.0.0.1:4100/else?code=3",
            "http://example.com/back?code=3",
            "https://127.0.0.1:4100/back?code=3",
            "http://127.0.0.1:4100/back?code=3\r\nX: 1",
            "3",
        ] {
            assert_eq!(split(other, link), None, "{other}");
        }
    }
}
