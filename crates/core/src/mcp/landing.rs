//! Where the page of a sign-in comes back to: an address of this machine that is open from the start of one sign-in to
//! its end. Nothing else answers there.

use super::signin::{self, Came};
use crate::{
    App,
    error::Result,
    server::{Body, whole},
};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{convert::Infallible, net::Ipv4Addr, pin::pin, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{oneshot, watch},
    time::sleep,
};

/// How long a person has to sign in.
const PATIENCE: Duration = Duration::from_secs(600);
pub const PATH: &str = "/callback";

pub struct Landing {
    listener: TcpListener,
    pub port: u16,
}

impl Landing {
    /// Opens the port of the last sign-in again, for a client may be registered for it, or another one if that is taken.
    /// `None` when it had to be that one.
    pub async fn open(last: Option<u16>, is_fixed: bool) -> Result<Option<Self>> {
        let at = |port| TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        let listener = match at(last.unwrap_or(0)).await {
            Err(_) if is_fixed && last.is_some() => return Ok(None),
            Err(_) => at(0).await?,
            Ok(listener) => listener,
        };
        let port = listener.local_addr()?.port();
        Ok(Some(Self { listener, port }))
    }

    /// Waits for the page of a sign-in, until that is `over` or takes too long.
    pub fn wait(self, app: &'static App, id: String, state: String, over: oneshot::Receiver<()>) {
        host::task::spawn(async move {
            let (mut over, mut late) = (over, pin!(sleep(PATIENCE)));
            let (is_open, closed) = watch::channel(());
            loop {
                tokio::select! {
                    came = self.listener.accept() => match came {
                        Ok((stream, _)) => drop(host::task::spawn(answer(stream, app, id.clone(), closed.clone()))),
                        Err(_) => sleep(Duration::from_millis(100)).await,
                    },
                    _ = &mut over => break,
                    () = &mut late => break signin::expire(app, &id, &state),
                }
            }
            drop((self.listener, is_open));
        });
    }
}

pub fn redirect(port: u16) -> String {
    format!("http://127.0.0.1:{port}{PATH}")
}

async fn answer(stream: TcpStream, app: &'static App, id: String, closed: watch::Receiver<()>) {
    let service = service_fn(move |request: Request<Incoming>| {
        let (id, mut closed) = (id.clone(), closed.clone());
        async move {
            if request.method() != Method::GET || request.uri().path() != PATH {
                let nothing = Response::builder().status(StatusCode::NOT_FOUND).body(whole("Not found"));
                return Ok::<_, Infallible>(nothing.expect("it has no header"));
            }
            let came = signin::come_back(app, &id, &request.uri().to_string()).await;
            if came != Came::Astray {
                // Who reads that it is over finds the address closed.
                let _ = closed.changed().await;
            }
            Ok(page(came))
        }
    });
    let mut connection = http1::Builder::new();
    connection.timer(TokioTimer::new()).keep_alive(false);
    // A browser that goes away in the middle is no concern of ours.
    let _ = connection.serve_connection(TokioIo::new(stream), service).await;
}

/// What the browser shows, which has nothing of what it brought.
fn page(came: Came) -> Response<Body> {
    let (status, title, words) = match came {
        Came::In => (StatusCode::OK, "Connected", "Boite is connected. You can close this tab and go back to Boite."),
        Came::Failed => (
            StatusCode::BAD_REQUEST,
            "Sign-in failed",
            "The sign-in did not complete. Go back to Boite to see why and try again.",
        ),
        Came::Astray => (
            StatusCode::BAD_REQUEST,
            "Sign-in not found",
            "This page does not belong to a sign-in in progress in Boite. Start again from Boite.",
        ),
    };
    let html = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>Boite · {title}</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:15vh auto;\
         padding:0 1.5rem}}</style><h1>{title}</h1><p>{words}</p></html>"
    );
    let response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header(REFERRER_POLICY, "no-referrer")
        .header(CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'");
    response.body(whole(html)).expect("its headers are written here")
}
