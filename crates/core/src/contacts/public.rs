//! What the internet knows of a machine that answers through Tailscale Funnel.
//!
//! Tailscale publishes its name minutes after Funnel is turned on. Whoever asks an ordinary resolver before that hears
//! "no such name" from it for five more minutes. The servers that hold the zone know the name the moment it is there,
//! so they are asked. This machine cannot see itself from outside: inside a tailnet its own name leads elsewhere.

use super::JOIN;
use crate::{App, web};
use anyhow::{Result, ensure};
use api::contacts::FunnelStatus as Status;
use futures_util::{
    future::{join_all, select_ok},
    stream::{FuturesUnordered, StreamExt},
};
use hyper::{Request, StatusCode, Uri, header::ACCEPT};
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{UdpSocket, lookup_host},
    time::{Instant, timeout},
};

const ZONE: &str = "ts.net";
/// Public resolvers that answer over HTTPS: for a network that lets no question about names out, and for where the
/// zone is held.
const RESOLVERS: [&str; 2] = ["https://dns.google/resolve", "https://cloudflare-dns.com/dns-query"];
const LIMIT: Duration = Duration::from_secs(10);
const LARGEST: usize = 16 << 10;
/// How long a server of the zone may take, how often it is asked, how many there are, and how long they are known.
const ANSWERS: Duration = Duration::from_secs(2);
const TRIES: usize = 2;
const SERVERS: usize = 4;
const KNOWN: Duration = Duration::from_secs(60 * 60);
/// How many of its addresses are tried before a machine counts as away.
const TRIED: usize = 2;
/// The two kinds of record that are asked for.
const ADDRESS: u16 = 1;
const SERVER: u16 = 2;
const NO_SUCH_NAME: u8 = 3;

/// The servers that hold the zone, and when they were found.
#[derive(Default)]
pub struct Live(Mutex<Option<(Instant, Vec<SocketAddr>)>>);

/// Whether somebody on the internet reaches this machine at `url`. The proof is its own refusal of whoever does not
/// say who they are, which nothing between the two would give.
pub async fn look(app: &App, url: &str) -> Status {
    let Ok(to) = url.parse::<Uri>() else { return Status::Unknown };
    let host = to.host().unwrap_or_default();
    let found = match zone(app, host).await {
        Some(found) => Some(found),
        None => resolve(host, ADDRESS).await.map(|all| all.iter().filter_map(|at| at.parse().ok()).collect()),
    };
    let Some(found) = found else { return Status::Unknown };
    if found.is_empty() {
        return Status::Unpublished;
    }
    let port = to.port_u16().unwrap_or(443);
    let asks = found.into_iter().take(TRIED).map(|at: Ipv4Addr| Box::pin(knock(url, (at, port).into())));
    if select_ok(asks).await.is_ok() { Status::Ready } else { Status::Unreachable }
}

async fn knock(url: &str, at: SocketAddr) -> Result<()> {
    let request = Request::post(format!("{url}{JOIN}")).body(vec![])?;
    let answer = web::whole(web::open_at(request, Some(at)), LIMIT, LARGEST).await?;
    ensure!(answer.status() == StatusCode::FORBIDDEN && answer.body().starts_with(b"x-boite-peer:"), "somebody else");
    Ok(())
}

/// Where a machine is that answers on the internet, when the names of this system do not know it.
pub enum Place {
    /// They do, or it is no such machine.
    Known,
    At(SocketAddr),
    /// It has no address yet.
    Nowhere,
    /// Nobody could be asked.
    Unknown,
}

pub async fn place(app: &App, to: &Uri) -> Place {
    let (host, port) = (to.host().unwrap_or_default(), to.port_u16().unwrap_or(443));
    if to.scheme_str() != Some("https") || lookup_host((host.trim_matches(['[', ']']), port)).await.is_ok() {
        return Place::Known;
    }
    if !is_in_zone(host) {
        return Place::Nowhere;
    }
    match zone(app, host).await {
        Some(found) => found.first().map_or(Place::Nowhere, |at| Place::At((*at, port).into())),
        None => Place::Unknown,
    }
}

fn is_in_zone(host: &str) -> bool {
    host.to_ascii_lowercase().strip_suffix(ZONE).is_some_and(|rest| rest.ends_with('.'))
}

/// Where a name leads, as the servers that hold the zone say. `None` when none of them answers.
async fn zone(app: &App, host: &str) -> Option<Vec<Ipv4Addr>> {
    if !is_in_zone(host) {
        return None;
    }
    let known = app.contacts.public.0.lock().clone().filter(|(at, _)| at.elapsed() < KNOWN);
    let servers = match known {
        Some((_, servers)) => servers,
        None => {
            let names = resolve(ZONE, SERVER).await?;
            let found = names.iter().take(SERVERS).map(|name| lookup_host((name.trim_end_matches('.'), 53)));
            let found: Vec<SocketAddr> =
                join_all(found).await.into_iter().flatten().flatten().filter(SocketAddr::is_ipv4).collect();
            if found.is_empty() {
                return None;
            }
            *app.contacts.public.0.lock() = Some((Instant::now(), found.clone()));
            found
        }
    };
    let mut answers: FuturesUnordered<_> = servers.into_iter().map(|server| ask(server, host)).collect();
    while let Some(answer) = answers.next().await {
        if answer.is_some() {
            return answer;
        }
    }
    None
}

/// Asks one of them.
async fn ask(server: SocketAddr, host: &str) -> Option<Vec<Ipv4Addr>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    // Nobody else is heard on it then.
    socket.connect(server).await.ok()?;
    let [first, second, ..] = api::random::<8>("");
    let question = question([first, second], host)?;
    let mut said = [0; 1024];
    for _ in 0..TRIES {
        socket.send(&question).await.ok()?;
        let answer = async {
            loop {
                let length = socket.recv(&mut said).await.ok()?;
                if said[..length].starts_with(&question[..2]) {
                    return Some(length);
                }
            }
        };
        if let Ok(Some(length)) = timeout(ANSWERS, answer).await {
            return addresses(&said[..length]);
        }
    }
    None
}

/// The question where a name leads, as it goes to a server.
fn question(id: [u8; 2], host: &str) -> Option<Vec<u8>> {
    let mut all = [&id[..], &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]].concat();
    for part in host.split('.') {
        all.push(u8::try_from(part.len()).ok().filter(|length| (1..64).contains(length))?);
        all.extend(part.as_bytes());
    }
    all.extend([0, 0, 1, 0, 1]);
    Some(all)
}

/// The addresses in an answer: none when there is no such name. `None` when it is no answer.
fn addresses(said: &[u8]) -> Option<Vec<Ipv4Addr>> {
    let number = |at: usize| Some(u16::from_be_bytes(said.get(at..at + 2)?.try_into().ok()?));
    // The end of a name: it is written out, or leads to where it was before.
    let past = |mut at: usize| loop {
        match *said.get(at)? {
            0 => return Some(at + 1),
            192.. => return Some(at + 2),
            length => at += usize::from(length) + 1,
        }
    };
    match said.get(3)? & 15 {
        0 => {}
        NO_SUCH_NAME => return Some(vec![]),
        _ => return None,
    }
    let mut at = 12;
    for _ in 0..number(4)? {
        at = past(at)? + 4;
    }
    let mut found = vec![];
    for _ in 0..number(6)? {
        at = past(at)?;
        let (kind, length) = (number(at)?, usize::from(number(at + 8)?));
        at += 10;
        let data = said.get(at..at + length)?;
        if kind == ADDRESS
            && let Ok(address) = <[u8; 4]>::try_from(data)
        {
            found.push(address.into());
        }
        at += length;
    }
    Some(found)
}

/// What public resolvers say of a name. `None` when none of them answers.
async fn resolve(name: &str, kind: u16) -> Option<Vec<String>> {
    for resolver in RESOLVERS {
        let request =
            Request::get(format!("{resolver}?name={name}&type={kind}")).header(ACCEPT, "application/dns-json");
        let answer = web::send(request.body(vec![]).ok()?).await.ok().filter(|answer| answer.status().is_success());
        let Some(said) = answer.and_then(|answer| serde_json::from_slice::<Value>(answer.body()).ok()) else {
            continue;
        };
        match said["Status"].as_u64() {
            Some(0) => {
                let records = said["Answer"].as_array().into_iter().flatten().filter(|one| one["type"] == kind);
                return Some(records.filter_map(|one| Some(one["data"].as_str()?.to_owned())).collect());
            }
            Some(3) => return Some(vec![]),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_of_names_is_understood() {
        let asked = question(*b"id", "desk.tail1.ts.net").unwrap();
        assert_eq!(asked[12..], *b"\x04desk\x05tail1\x02ts\x03net\0\0\x01\0\x01");
        assert!(question(*b"id", "desk..net").is_none());
        // The name leads to another one, whose address is there too.
        let mut said = asked.clone();
        (said[2], said[7]) = (0x84, 2);
        said.extend(b"\xc0\x0c\0\x05\0\x01\0\0\0\x3c\0\x02\xc0\x11");
        said.extend(b"\xc0\x11\0\x01\0\x01\0\0\0\x3c\0\x04\xcb\0\x71\x07");
        assert_eq!(addresses(&said).unwrap(), [Ipv4Addr::new(203, 0, 113, 7)]);
        assert!(addresses(&said[..said.len() - 1]).is_none());
        (said[3], said[7]) = (NO_SUCH_NAME, 0);
        assert_eq!(addresses(&said).unwrap(), Vec::<Ipv4Addr>::new());
        said[3] = 2;
        assert!(addresses(&said).is_none());
        assert!(is_in_zone("desk.tail1.TS.net") && !is_in_zone("ts.net") && !is_in_zone("desk.notts.net"));
    }
}
