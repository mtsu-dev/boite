//! What the window asks of the core for a person: a method, what goes with it and what its answer becomes. An [`Order`]
//! carries one from where a person asked it to the link.

use crate::{app::Order, facts::Fact, link::Link, store::News};
use api::{Json, Method, MochiId, Problem, mcp::SignIn, threads::Thread};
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

    /// Asks what a page shows.
    pub fn learn<M: Method<Params: Clone + Sync>>(params: M::Params) -> Self {
        Self::of::<M>(params, |answer| News::Learned(Fact::of::<M>(answer)))
    }

    /// The same of a mochi: nobody hears it once the person is with another.
    pub fn about<M: Method<Params: Clone + Sync>>(mochi: MochiId, params: M::Params) -> Self {
        Self::of::<M>(params, move |answer| News::Learned(Fact::of::<M>(answer).about(mochi)))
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

    /// Makes a conversation from another one, and goes to it.
    pub fn fork<M: Method<Params: Clone + Sync, Answer = Json<Thread>>>(params: M::Params) -> Self {
        let forked = |thread| News::Created(Box::new(thread), None);
        Self::Ask(Ask::of::<M>(params, move |answer| News::read(answer, forked)))
    }

    /// A step of the sign-in of an MCP server.
    pub fn sign<M: Method<Params: Clone + Sync, Answer = SignIn>>(params: M::Params) -> Self {
        Self::ask::<M>(params, |sign| News::Sign(sign, true))
    }
}
