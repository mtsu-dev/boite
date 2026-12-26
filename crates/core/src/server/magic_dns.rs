//! The name of this machine in its tailnet, from the resolver that Tailscale has on every machine.
//!
//! The system's own answers with the bare name of the host, and the program of Tailscale is not always to be found. One
//! datagram goes to an address that leads to its service on this very machine, and only that service answers.

use anyhow::{Context, Result, anyhow, ensure};
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::UdpSocket, time::timeout};

pub const RESOLVER: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::new(100, 100, 100, 100)), 53);
const LIMIT: Duration = Duration::from_millis(1500);
/// Names by their address, among those of the internet.
const ASKS: [u8; 4] = [0, 12, 0, 1];

/// What `resolver` calls `address`, if it is a name that another machine could look up.
pub async fn name(address: Ipv4Addr, resolver: SocketAddr) -> Option<String> {
    let name = timeout(LIMIT, ask(address, resolver)).await.ok()?.ok()?.to_lowercase();
    let is_label = |label: &str| {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
        !label.is_empty() && label.chars().all(is_plain) && !label.starts_with('-') && !label.ends_with('-')
    };
    (name.contains('.') && name.split('.').all(is_label)).then_some(name)
}

async fn ask(address: Ipv4Addr, resolver: SocketAddr) -> Result<String> {
    let mut id = [0; 2];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id).map_err(|_| anyhow!("no chance"))?;
    let [a, b, c, d] = address.octets();
    let mut question = [&id[..], &[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]].concat();
    for label in format!("{d}.{c}.{b}.{a}.in-addr.arpa").split('.') {
        question.push(label.len() as u8);
        question.extend(label.bytes());
    }
    question.push(0);
    question.extend(ASKS);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    // Whatever comes from elsewhere is not heard.
    socket.connect(resolver).await?;
    socket.send(&question).await?;
    let mut answer = [0; 1232];
    loop {
        let length = socket.recv(&mut answer).await?;
        if answer[..length].starts_with(&id) {
            return read(&answer[..length]);
        }
    }
}

/// The first name in an answer.
fn read(answer: &[u8]) -> Result<String> {
    let number = |at: usize| -> Result<usize> {
        let bytes = answer.get(at..at + 2).context("it ends early")?;
        Ok(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    let flags = number(2)?;
    ensure!(flags & 0x8000 != 0 && flags & 0xf == 0, "it is no answer");
    let mut at = 12;
    for _ in 0..number(4)? {
        at = labels(answer, at)?.1 + ASKS.len();
    }
    for _ in 0..number(6)? {
        at = labels(answer, at)?.1;
        if number(at)? == 12 {
            return Ok(labels(answer, at + 10)?.0);
        }
        at += 10 + number(at + 8)?;
    }
    Err(anyhow!("it has no name"))
}

/// The name at a place, and where what follows it begins. A name may go on where another one is.
fn labels(answer: &[u8], mut at: usize) -> Result<(String, usize)> {
    let (mut name, mut end) = (Vec::new(), None);
    // No more than the longest name has, so that one which goes round ends.
    for _ in 0..128 {
        let length = usize::from(*answer.get(at).context("it ends early")?);
        match length {
            0 => return Ok((name.join("."), end.unwrap_or(at + 1))),
            1..=63 => {
                let label = answer.get(at + 1..at + 1 + length).context("it ends early")?;
                name.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + length;
            }
            0xc0.. => {
                end = end.or(Some(at + 2));
                at = (length & 0x3f) << 8 | usize::from(*answer.get(at + 1).context("it ends early")?);
            }
            _ => break,
        }
    }
    Err(anyhow!("its name makes no sense"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Ipv4Addr = Ipv4Addr::new(100, 101, 102, 103);

    /// What comes back for one question, from a resolver that answers with what `answers` makes of it.
    async fn told(answers: fn(&[u8]) -> Vec<Vec<u8>>) -> Option<String> {
        let resolver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = resolver.local_addr().unwrap();
        let serving = host::task::spawn(async move {
            let mut question = [0; 512];
            let (length, from) = resolver.recv_from(&mut question).await.unwrap();
            for answer in answers(&question[..length]) {
                resolver.send_to(&answer, from).await.unwrap();
            }
        });
        let name = name(HERE, address).await;
        serving.await.unwrap();
        name
    }

    /// The question again, with one answer whose name is `name` and then a pointer to `tail`.
    fn answer(question: &[u8], name: &[u8]) -> Vec<u8> {
        let mut answer = question.to_vec();
        answer[2..8].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 1]);
        answer.extend([0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 60, 0, name.len() as u8]);
        answer.extend(name);
        answer
    }

    #[tokio::test]
    async fn the_resolver_of_a_tailnet_names_this_machine() {
        let full = told(|question| vec![answer(question, b"\x06Laptop\x08tail1234\x02ts\x03net\0")]);
        assert_eq!(full.await.as_deref(), Some("laptop.tail1234.ts.net"));
        // `arpa` is where the question ends.
        let pointed = told(|question| vec![answer(question, b"\x06laptop\xc0\x24")]);
        assert_eq!(pointed.await.as_deref(), Some("laptop.arpa"));
        let late = told(|question| {
            let mut other = answer(question, b"\x05other\x02ts\x03net\0");
            other[0] ^= 1;
            vec![other, answer(question, b"\x04mine\x02ts\x03net\0")]
        });
        assert_eq!(late.await.as_deref(), Some("mine.ts.net"));
    }

    #[tokio::test]
    async fn what_is_no_name_is_none() {
        assert_eq!(told(|question| vec![answer(question, b"\x06laptop\0")]).await, None, "nobody looks that up");
        assert_eq!(told(|question| vec![answer(question, b"\x05a b/c\x02ts\0")]).await, None);
        assert_eq!(told(|question| vec![answer(question, b"\xc0\x2f")]).await, None, "it goes round");
        assert_eq!(told(|question| vec![answer(question, b"\x3fshort")]).await, None);
        assert_eq!(told(|question| vec![question[..2].to_vec()]).await, None);
        let refused = |question: &[u8]| {
            let mut answer = answer(question, b"\x06laptop\x02ts\0");
            answer[3] |= 3;
            vec![answer]
        };
        assert_eq!(told(refused).await, None);
    }
}
