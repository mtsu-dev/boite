//! What the window asks of the core for a person: a method, what goes with it and what its answer becomes. An [`Order`]
//! carries one from where a person asked it to the link.

use crate::{
    app::Order,
    facts::{Fact, Mark},
    link::Link,
    store::{Change, News},
};
use api::{
    Json, Method, MochiId, Problem,
    mcp::SignIn,
    settings,
    threads::{List, ListParams, Thread},
};
use serde_json::Value;
use std::{fmt, sync::Arc};

/// Something to ask of the core, once more each time it runs.
#[derive(Clone)]
pub struct Ask {
    name: &'static str,
    run: Arc<dyn Fn(&Link) + Send + Sync>,
}

impl fmt::Debug for Ask {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name)
    }
}

impl Ask {
    pub fn run(&self, link: &Link) {
        (self.run)(link);
    }

    /// Asks it, and hands over what `then` makes of the answer with the rest of the news.
    pub fn of<M: Method<Params: Clone + Sync>>(
        params: M::Params,
        then: impl Fn(Result<M::Answer, Problem>) -> News + Clone + Send + Sync + 'static,
    ) -> Self {
        Self::by(M::NAME, move |link| link.try_ask::<M>(params.clone(), then.clone()))
    }

    /// The same for what is more than one question.
    pub fn by(name: &'static str, run: impl Fn(&Link) + Send + Sync + 'static) -> Self {
        Self { name, run: Arc::new(run) }
    }

    /// Every conversation, with those that are done or put away when `all` are wanted.
    pub fn list(all: bool) -> Self {
        Self::by(List::NAME, move |link| {
            let params = ListParams { include_archived: all, ..ListParams::default() };
            link.latest::<List>(String::new(), params, listed);
        })
    }

    /// Asks what a page shows.
    pub fn learn<M: Method<Params: Clone + Sync>>(params: M::Params) -> Self {
        Self::of::<M>(params, |answer| News::Learned(Fact::of::<M>(answer)))
    }

    /// The same of a mochi: nobody hears it once the person is with another.
    pub fn about<M: Method<Params: Clone + Sync>>(mochi: MochiId, params: M::Params) -> Self {
        Self::of::<M>(params, move |answer| News::Learned(Fact::of::<M>(answer).about(mochi)))
    }
}

/// The list says itself that they could not be read, with a way to ask again.
fn listed(answer: Result<Json<Vec<Thread>>, Problem>) -> News {
    match News::read(answer, Change::Threads) {
        News::Refused(_) => Change::Unlisted.into(),
        news => news,
    }
}

impl Order {
    /// Has the core do something whose effect comes as events.
    pub fn tell<M: Method<Params: Clone + Sync>>(params: M::Params) -> Self {
        Self::ask::<M>(params, |_| News::Done)
    }

    /// Has it do something that no event tells, then asks again for what the page shows.
    pub fn change<M: Method<Params: Clone + Sync>>(params: M::Params) -> Self {
        Self::ask::<M>(params, |_| News::Stale)
    }

    /// Asks for what the window has something to do with. A refusal is said.
    pub fn ask<M: Method<Params: Clone + Sync>>(
        params: M::Params,
        news: impl Fn(M::Answer) -> News + Clone + Send + Sync + 'static,
    ) -> Self {
        Self::Ask(Ask::of::<M>(params, move |answer| News::or_refused(answer, &news)))
    }

    pub fn learn<M: Method<Params: Clone + Sync>>(params: M::Params) -> Self {
        Self::Ask(Ask::learn::<M>(params))
    }

    /// Asks what a page shows of one of several.
    pub fn learn_to<M: Method<Params: Clone + Sync>>(mark: Mark, params: M::Params) -> Self {
        Self::Ask(Ask::of::<M>(params, move |answer| News::Learned(Fact::of::<M>(answer).to(mark))))
    }

    /// Hands over what a person wrote. The mark says whether the core took it, and a refusal is said.
    pub fn hands<M: Method<Params: Clone + Sync>>(
        mark: Mark,
        params: M::Params,
        news: impl Fn(M::Answer) -> News + Clone + Send + Sync + 'static,
    ) -> Self {
        Self::Ask(Ask::of::<M>(params, move |answer| {
            News::Handed(mark, answer.is_ok(), Box::new(News::or_refused(answer, &news)))
        }))
    }

    /// Changes a setting for a page that hears what became of it: until then nothing is known of the last change.
    pub fn sets(key: &str, value: Value) -> [Self; 2] {
        let params = [(key.to_string(), value)].into_iter().collect();
        [Self::Unlearn(|facts| facts.forget::<settings::Set>()), Self::learn::<settings::Set>(params)]
    }

    /// Makes a conversation from another one, and goes to it.
    pub fn fork<M: Method<Params: Clone + Sync, Answer = Json<Thread>>>(params: M::Params) -> Self {
        let forked = |thread| News::Created(Box::new(thread), None);
        Self::Ask(Ask::of::<M>(params, move |answer| News::read(answer, forked)))
    }

    /// A step of the sign-in of an MCP server.
    pub fn sign<M: Method<Params: Clone + Sync, Answer = SignIn>>(params: M::Params) -> Self {
        Self::ask::<M>(params, News::Sign)
    }
}

#[cfg(test)]
mod tests {
    use super::listed;
    use crate::store::{News, Store};
    use api::{Json, Problem};

    #[test]
    fn a_list_that_was_refused_is_told_until_one_comes() {
        let mut store = Store::default();
        let mut hears = |answer| {
            let News::Store(change) = listed(answer) else { panic!("the list says it itself") };
            store.apply(change);
            store.unlisted
        };
        assert!(hears(Err(Problem { code: 1, message: "Busy".into(), data: None })));
        assert!(!hears(Ok(Json::new(&Vec::new()))));
    }
}
