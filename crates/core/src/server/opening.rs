//! The door until the core serves, for a server that takes over a large journal from a slow disk.
//!
//! What brings a server its next version is still the program of the one before. It gives this one half a minute to say
//! which it is, and then puts the other one back: on such a disk no update would ever stay. So once half of that is over,
//! the core says that it is there, and to whoever wants more, that it is not ready yet. Whoever knocks before that waits.
//! What makes a start fail does so sooner, and the other one is still put back, but for one thing: a journal whose list of
//! conversations cannot be read. No Boite can show it, and its folder has the copy that the update made before.

use super::{Record, about, reply};
use crate::{error::log, update};
use anyhow::Result;
use host::task::Task;
use hyper::{Request, StatusCode, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::json;
use std::{convert::Infallible, future::pending, net::IpAddr, path::Path, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::{sleep, timeout},
};

/// Half of the time that it has.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long whoever knocks has to say what they want.
const HEARS: Duration = Duration::from_secs(5);
/// How long to wait after something the system refused.
const BREATH: Duration = Duration::from_secs(1);

/// How long the core of `dir` may say nothing. The desktop app has a file that tells it what the core is at, and would
/// take one that answers for one that serves.
pub fn patience(program: &Path, dir: &Path) -> Option<Duration> {
    update::is_server(program, dir).then_some(PATIENCE)
}

pub struct Opening {
    ends: oneshot::Sender<()>,
    task: Task<TcpListener>,
}

impl Opening {
    /// Has the door until its [end](Self::end). When that takes longer than `patience`, it answers there, and `record`
    /// is written where the core is found.
    pub fn begin(listener: TcpListener, path: &Path, record: &Record, patience: Option<Duration>) -> Self {
        let (ends, mut ended) = oneshot::channel();
        let (path, record) = (path.to_owned(), record.clone());
        let task = host::task::spawn(async move {
            let takes_long = async {
                match patience {
                    Some(patience) => sleep(patience).await,
                    None => pending().await,
                }
            };
            tokio::select! {
                _ = &mut ended => return listener,
                () = takes_long => log!(Info, "Boite {} is not ready yet, and says so", *update::VERSION),
            }
            if let Err(error) = record.write(&path) {
                log!("{} stays as it is until the core serves: {error:#}", path.display());
            }
            loop {
                tokio::select! {
                    _ = &mut ended => return listener,
                    knock = listener.accept() => match knock {
                        Ok((stream, from)) => drop(host::task::spawn(answer(stream, from.ip()))),
                        // Too many files are open, most likely: that passes.
                        Err(_) => sleep(BREATH).await,
                    },
                }
            }
        });
        Self { ends, task }
    }

    /// Gives the door to the core.
    pub async fn end(self) -> Result<TcpListener> {
        let _ = self.ends.send(());
        Ok(self.task.await?)
    }
}

async fn answer(stream: TcpStream, from: IpAddr) {
    let answer = service_fn(move |request: Request<Incoming>| async move {
        Ok::<_, Infallible>(match request.uri().path() {
            "/health" => about::health(request.headers(), from),
            _ => reply(StatusCode::SERVICE_UNAVAILABLE, &json!({ "error": "Boite is starting." })),
        })
    });
    let mut http = http1::Builder::new();
    // Whoever has another question asks the core.
    http.timer(TokioTimer::new()).keep_alive(false);
    let _ = timeout(HEARS, http.serve_connection(TokioIo::new(stream), answer)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::Time;
    use serde_json::Value;
    use std::{env, fs, net::SocketAddr, process};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn ask(at: SocketAddr, path: &str, header: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(at).await.unwrap();
        let asked = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{header}\r\n");
        stream.write_all(asked.as_bytes()).await.unwrap();
        let mut said = String::new();
        stream.read_to_string(&mut said).await.unwrap();
        let (head, body) = said.split_once("\r\n\r\n").unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
    }

    #[tokio::test]
    async fn a_start_that_takes_long_says_which_core_it_is() {
        let dir = env::temp_dir().join(format!("boite-opening-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (path, listener) = (dir.join("core.json"), TcpListener::bind(("127.0.0.1", 0)).await.unwrap());
        let at = listener.local_addr().unwrap();
        let (pid, version) = (process::id(), update::VERSION.clone());
        let (host, port, token) = (at.ip().to_string(), at.port(), "of its owner".to_string());
        let record = Record { host, port, token, pid, started_at: Time::now(), start_key: None, version };

        let listener = Opening::begin(listener, &path, &record, Some(HEARS)).end().await.unwrap();
        assert!(!path.exists(), "a core that is soon there writes that itself");

        let opening = Opening::begin(listener, &path, &record, Some(Duration::ZERO));
        let whole = json!({ "ok": true, "version": record.version, "pid": pid, "bundleHash": null });
        assert_eq!(ask(at, "/health", "").await, (200, whole));
        assert_eq!(ask(at, "/health", "X-Forwarded-For: 192.0.2.1\r\n").await, (200, json!({ "ok": true })));
        assert_eq!(ask(at, "/rpc", "").await, (503, json!({ "error": "Boite is starting." })));
        let said = serde_json::from_slice::<Record>(&fs::read(&path).unwrap()).unwrap();
        assert_eq!((said.port, said.token, said.pid), (port, record.token, pid));
        assert_eq!(opening.end().await.unwrap().local_addr().unwrap(), at);
        fs::remove_dir_all(dir).unwrap();
    }
}
