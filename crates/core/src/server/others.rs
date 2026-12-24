//! What those say who are not the owner: a service, another machine, an agent outside Boite, a contact. Whoever is wrong
//! too often is [heard no more](super::strangers).

use super::{Body, Server, answers::too_many, proxies, who::elsewhere};
use crate::{
    contacts, group,
    mochis::{self, triggers::webhook},
};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{HeaderMap, RETRY_AFTER},
};
use std::net::IpAddr;
use tokio::sync::watch;

impl Server {
    /// Who speaks at a door that is open to anybody, through a proxy of the owner or not. None is this machine.
    fn sender(&self, headers: &HeaderMap, from: IpAddr) -> Option<IpAddr> {
        proxies::behind(self.app, headers, from).or_else(|| elsewhere(headers, from))
    }

    /// A service outside says what happened. One that is wrong too often is heard no more, from however many addresses
    /// of its network it comes.
    pub async fn webhook(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let distant = self.sender(request.headers(), from);
        if distant.is_some_and(|distant| self.strangers.knock(distant).is_none()) {
            return too_many();
        }
        let answer = webhook::answer(self.app, request, distant.unwrap_or(from)).await;
        // To come too soon, or twice, is no mistake.
        let is_wrong = matches!(answer.status().as_u16(), 400 | 401 | 404 | 405 | 408 | 413)
            || answer.status() == StatusCode::TOO_MANY_REQUESTS && !answer.headers().contains_key(RETRY_AFTER);
        if let Some(knock) = distant.filter(|_| is_wrong).and_then(|distant| self.strangers.knock(distant)) {
            knock.refused().await;
        }
        answer
    }

    /// Another machine of the group speaks, or one that comes with an invitation.
    pub async fn machine(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let from = elsewhere(request.headers(), from).unwrap_or(from);
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let refusal = if request.uri().path() == group::JOIN {
            match group::welcome(self.app, request).await {
                Some(answer) => return answer,
                None => group::unknown(),
            }
        } else {
            match group::hear(self.app, request).await {
                Ok(heard) => {
                    drop(knock);
                    return heard.answer(self.app).await.reply();
                }
                Err(refusal) => refusal,
            }
        };
        if refusal.status() == StatusCode::FORBIDDEN {
            knock.refused().await;
        }
        refusal
    }

    /// An agent outside Boite speaks to a mochi.
    pub async fn outsider(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let Some(from) = self.sender(request.headers(), from) else {
            return mochis::remote::answer(self.app, request).await;
        };
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let answer = mochis::remote::answer(self.app, request).await;
        // To ask with another method is no mistake: each agent of MCP asks so whether it can listen here.
        if [StatusCode::UNAUTHORIZED, StatusCode::NOT_FOUND].contains(&answer.status()) {
            knock.refused().await;
        }
        answer
    }

    /// The machine of somebody else speaks: a contact, or one that comes with an invitation.
    pub async fn contact(
        &'static self,
        request: Request<Incoming>,
        from: IpAddr,
        door: watch::Receiver<()>,
    ) -> Response<Body> {
        let from = elsewhere(request.headers(), from).unwrap_or(from);
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let answer = match request.uri().path() {
            contacts::JOIN => contacts::welcome(self.app, request).await,
            contacts::LINK => contacts::greet(self.app, request, door),
            _ => match contacts::hear(self.app, request).await {
                Ok(heard) => {
                    drop(knock);
                    return heard.answer(self.app).await.reply();
                }
                Err(refusal) => refusal,
            },
        };
        if answer.status() == StatusCode::FORBIDDEN {
            knock.refused().await;
        }
        answer
    }
}
