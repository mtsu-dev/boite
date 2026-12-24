//! A server with several addresses, of which some may lead nowhere: a network can say that it has IPv6 and lose all that
//! goes there. Whoever tried one after the other would wait for minutes.

use futures_util::{StreamExt, stream::FuturesUnordered};
use std::{future::pending, io, net::SocketAddr, time::Duration};
use tokio::{net::TcpStream, time::sleep};

/// How long an address is tried before the next one is as well.
const ALONE: Duration = Duration::from_millis(250);

/// The way to the first address that answers.
pub async fn connect(to: impl IntoIterator<Item = SocketAddr>) -> io::Result<TcpStream> {
    first(to.into_iter().collect(), TcpStream::connect).await
}

async fn first<S, F: Future<Output = io::Result<S>>>(
    mut to: Vec<SocketAddr>,
    open: impl Fn(SocketAddr) -> F,
) -> io::Result<S> {
    // The system says which kind it would rather have. The other kind is next, before more of the same.
    if let Some(other) = to.iter().position(|at| at.is_ipv4() != to[0].is_ipv4()) {
        to[1..=other].rotate_right(1);
    }
    let (mut left, mut tried, mut why) = (to.into_iter(), FuturesUnordered::new(), None);
    loop {
        match left.next() {
            Some(at) => tried.push(open(at)),
            None if tried.is_empty() => return Err(why.unwrap_or_else(|| io::ErrorKind::NotFound.into())),
            None => {}
        }
        let is_last = left.len() == 0;
        let alone = async { if is_last { pending().await } else { sleep(ALONE).await } };
        tokio::select! {
            Some(answer) = tried.next() => match answer {
                Ok(way) => return Ok(way),
                Err(error) => why = why.or(Some(error)),
            },
            () = alone => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::time::timeout;

    #[tokio::test]
    async fn an_address_that_leads_nowhere_holds_nobody() {
        let all = ["[2001:db8::1]:1", "[2001:db8::2]:2", "[2001:db8::3]:3", "192.0.2.4:4", "192.0.2.5:5"];
        let all = || all.map(|at| at.parse::<SocketAddr>().unwrap()).to_vec();
        // Which one is answered by whom: those before 4 by nobody, 4 as the test says, 5 by a server.
        let ask = async |fourth: Option<bool>| {
            let asked = Mutex::new(vec![]);
            let open = |at: SocketAddr| {
                asked.lock().unwrap().push(at.port());
                async move {
                    match (at.port(), fourth) {
                        (4, Some(true)) | (5, _) => Ok(at.port()),
                        (4, Some(false)) => Err(io::ErrorKind::ConnectionRefused.into()),
                        _ => pending().await,
                    }
                }
            };
            let way = timeout(Duration::from_secs(5), first(all(), open)).await.expect("nobody waits for it");
            (way.unwrap(), asked.into_inner().unwrap())
        };
        assert_eq!(ask(Some(true)).await, (4, vec![1, 4]));
        assert_eq!(ask(Some(false)).await, (5, vec![1, 4, 2, 3, 5]));
        assert_eq!(ask(None).await, (5, vec![1, 4, 2, 3, 5]));
    }

    #[tokio::test]
    async fn the_first_refusal_says_why() {
        let refuses = async |at: SocketAddr| Err::<(), _>(io::Error::other(at.to_string()));
        let all = ["192.0.2.1:1", "192.0.2.2:2"].map(|at| at.parse().unwrap()).to_vec();
        assert_eq!(first(all, refuses).await.unwrap_err().to_string(), "192.0.2.1:1");
        assert!(first(vec![], refuses).await.is_err());
    }
}
