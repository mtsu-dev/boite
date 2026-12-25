//! What this core knows of the sources, for all of its conversations: which there are, which refused lately, and which
//! one each conversation is on.
//!
//! It goes with the core. The next one asks a source that refused once more, and hears it again.

use super::{
    asked::Asked,
    sources::{self, AUTO},
};
use crate::{
    App,
    error::log,
    gateway::{Address, offer::Offer},
    shared::Shared,
    web,
};
use agents::dsh::ROUTE;
use api::ThreadId;
use hyper::{HeaderMap, Response, StatusCode, body::Incoming, header::RETRY_AFTER};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long the list of a gateway stands.
const LISTED: Duration = Duration::from_secs(5 * 60);
/// How long a source that refused is asked last, unless it says so itself. It is not believed for longer than the
/// other: a plan can be raised, or start again early.
const REST: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(5 * 60);
pub const FAILED: &str = "The Douane request failed";

#[derive(Default)]
pub struct Known {
    /// The routes that Auto can take, by gateway.
    routes: Shared<String, Vec<String>>,
    /// Until when a route is asked after the others, by gateway and by its name.
    rests: Mutex<HashMap<String, Instant>>,
    /// The route that answered a conversation last: the cache of that one has what was said there.
    last: Mutex<HashMap<ThreadId, String>>,
}

/// Why nobody answered, as the agent hears it.
pub type Refused = (StatusCode, String);

impl Known {
    /// Has a source take what a conversation asks, or a question of none: the one that its model names and no other, or
    /// for Auto the first that does not refuse. Whoever asked hears of a refusal only when it was the last.
    pub async fn send(
        &self,
        gateway: &Address,
        thread: Option<ThreadId>,
        model: &str,
        asked: &Asked,
    ) -> Result<(String, Response<Incoming>), Refused> {
        let failed = || (StatusCode::BAD_GATEWAY, FAILED.to_string());
        let session =
            thread.map_or_else(|| format!("dsh-one-shot-{}", agents::uuid('4')), |thread| format!("dsh-{thread}"));
        let mut refusals = vec![];
        let mut last = StatusCode::NOT_FOUND;
        for route in self.order(gateway, thread, model).await {
            let request = asked.to(&route).and_then(|body| gateway.request(&session, body)).map_err(|_| failed())?;
            let answer = web::open(request).await.map_err(|_| failed())?;
            last = answer.status();
            if last.is_success() {
                self.answered(gateway, thread, &route);
                return Ok((route, answer));
            }
            if last.is_redirection() {
                return Err(failed());
            }
            refusals.push(format!("{} {}", sources::name(&route), last.as_u16()));
            if !is_of_source(last) {
                break;
            }
            self.rest(gateway, &route, pause(answer.headers()));
        }
        if refusals.is_empty() {
            let words = "Douane serves no DeepSeek subscription Auto can use: pick a source by name";
            return Err((last, words.into()));
        }
        Err((last, format!("Douane refused the DeepSeek request ({})", refusals.join(", "))))
    }

    async fn order(&self, gateway: &Address, thread: Option<ThreadId>, model: &str) -> Vec<String> {
        if model != AUTO {
            return vec![model.into()];
        }
        let find = async {
            let offers: Vec<_> = gateway.rows().await?.iter().filter_map(Offer::of).collect();
            Ok(sources::routes(&offers))
        };
        // The one source that every version of this agent had. The next request asks for the list again.
        let routes = self.routes.keep(gateway.route(), LISTED, find).await.unwrap_or_else(|_| vec![ROUTE.into()]);
        let last = thread.and_then(|thread| self.last.lock().get(&thread).cloned());
        let rests = self.rests.lock();
        let until = |route: &String| rests.get(&key(gateway, route)).copied();
        ordered(routes, last.as_ref(), Instant::now(), until)
    }

    fn answered(&self, gateway: &Address, thread: Option<ThreadId>, route: &str) {
        self.rests.lock().remove(&key(gateway, route));
        let Some(thread) = thread else { return };
        if self.last.lock().insert(thread, route.into()).is_none_or(|before| before != route) {
            log!(Info, "dsh: source={route}");
        }
    }

    /// A source is asked after the others for a while.
    fn rest(&self, gateway: &Address, route: &str, time: Duration) {
        let now = Instant::now();
        let mut rests = self.rests.lock();
        rests.retain(|_, until| *until > now);
        rests.insert(key(gateway, route), now + time);
    }

    /// The same for one that let somebody else pay than its plan.
    pub fn unpaid(&self, gateway: &Address, route: &str) {
        self.rest(gateway, route, LONGEST);
    }
}

/// The process of a conversation is over. The next one starts with the first source again.
pub fn forget(app: &App, thread: ThreadId) {
    app.sources.last.lock().remove(&thread);
}

/// Another key of the same gateway may have other plans.
fn key(gateway: &Address, route: &str) -> String {
    format!("{} {route}", gateway.route())
}

/// The one a conversation is on comes first, and those that rest come last: they may be all there is.
fn ordered(
    mut routes: Vec<String>,
    last: Option<&String>,
    now: Instant,
    until: impl Fn(&String) -> Option<Instant>,
) -> Vec<String> {
    routes.sort_by_key(|route| {
        let rests = until(route).is_some_and(|until| until > now);
        if rests { 2 } else { i32::from(Some(route) != last) }
    });
    routes
}

/// Whether a refusal is about the source and not about what was asked: signed out, out of quota, without the model, or
/// down. Another can still answer.
fn is_of_source(status: StatusCode) -> bool {
    matches!(status.as_u16(), 401 | 402 | 403 | 404 | 429) || status.is_server_error()
}

fn pause(headers: &HeaderMap) -> Duration {
    let told = headers.get(RETRY_AFTER).and_then(|told| told.to_str().ok()?.trim().parse::<f64>().ok());
    let told = told.filter(|seconds| *seconds > 0.0);
    told.map_or(REST, |seconds| Duration::from_secs_f64(seconds.min(LONGEST.as_secs_f64())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_that_refused_is_asked_last_and_the_one_that_answered_first() {
        let now = Instant::now();
        let order = |last: Option<&str>, resting: &[(&str, u64)]| {
            let last = last.map(String::from);
            let until = |route: &String| {
                let until = resting.iter().find(|(known, _)| known == route)?.1;
                Some(now + Duration::from_secs(until))
            };
            let now = now + Duration::from_secs(10);
            ordered(["a", "b", "c"].map(String::from).into(), last.as_ref(), now, until).join(" ")
        };
        assert_eq!(order(None, &[]), "a b c");
        assert_eq!(order(Some("c"), &[]), "c a b");
        assert_eq!(order(Some("b"), &[("a", 60), ("b", 60)]), "c a b");
        assert_eq!(order(None, &[("a", 5)]), "a b c", "it had its rest");
        assert_eq!(order(None, &[("a", 60), ("b", 60), ("c", 60)]), "a b c", "nobody else is there");
    }

    #[test]
    fn another_source_is_asked_unless_the_request_is_wrong() {
        let moves = |status: u16| is_of_source(StatusCode::from_u16(status).unwrap());
        assert!([401, 402, 403, 404, 429, 500, 503, 529].into_iter().all(moves));
        assert!(![400, 405, 413, 422].into_iter().any(moves));
    }

    #[test]
    fn a_source_rests_for_as_long_as_it_says_and_five_minutes_at_most() {
        let rests = |told: Option<&str>| {
            let mut headers = HeaderMap::new();
            told.map(|told| headers.insert(RETRY_AFTER, told.parse().unwrap()));
            pause(&headers).as_secs()
        };
        let told = [None, Some("20"), Some("3600"), Some("0"), Some("Thu, 24 Dec 2026 15:00:00 GMT"), Some("inf")];
        assert_eq!(told.map(rests), [60, 20, 300, 60, 60, 300]);
    }
}
