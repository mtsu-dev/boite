//! What a page asked of the core, by the method that answers it. It is asked when the page opens and dropped when it
//! closes, but for what the foot of the list shows.

use crate::{app::Order, link::Link, store::News};
use api::{Method, MochiId, Problem, accounts, installs, mcp::SignIn, mochis, update};
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    fmt,
    sync::Arc,
};

#[derive(Default)]
pub struct Facts(HashMap<TypeId, Box<dyn Any + Send>>);

/// The answer of a method, or why there is none.
pub struct Fact {
    of: TypeId,
    /// The mochi it says something of, when only its own pages show it.
    pub about: Option<MochiId>,
    answer: Box<dyn Any + Send>,
}

impl Fact {
    /// What it says, when it is the answer of this method.
    pub fn read<M: Method>(&self) -> Option<&M::Answer> {
        self.answer.downcast_ref::<Result<M::Answer, String>>().filter(|_| self.of == TypeId::of::<M>())?.as_ref().ok()
    }

    pub fn of<M: Method>(answer: Result<M::Answer, Problem>) -> Self {
        Self { of: TypeId::of::<M>(), about: None, answer: Box::new(answer.map_err(|problem| problem.message)) }
    }
}

impl Facts {
    pub fn keep(&mut self, fact: Fact) {
        self.0.insert(fact.of, fact.answer);
    }

    /// Nothing until the core answered.
    pub fn of<M: Method>(&self) -> Option<Result<&M::Answer, &str>> {
        let answer = self.0.get(&TypeId::of::<M>())?.downcast_ref::<Result<M::Answer, String>>()?;
        Some(answer.as_ref().map_err(|reason| &**reason))
    }

    /// The answer when there is one.
    pub fn known<M: Method>(&self) -> Option<&M::Answer> {
        self.of::<M>()?.ok()
    }

    /// What was shown once, such as a key.
    pub fn forget<M: Method>(&mut self) {
        self.0.remove(&TypeId::of::<M>());
    }

    pub fn drop_pages(&mut self) {
        let stays = [
            TypeId::of::<accounts::Quotas>(),
            TypeId::of::<update::Get>(),
            TypeId::of::<installs::Updates>(),
            TypeId::of::<mochis::Get>(),
        ];
        self.0.retain(|of, _| stays.contains(of));
    }
}

/// Something to ask of the core that needs nothing else of the window.
#[derive(Clone)]
pub struct Errand {
    name: &'static str,
    run: Arc<dyn Fn(&Link) + Send + Sync>,
}

impl fmt::Debug for Errand {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name)
    }
}

impl Errand {
    pub fn run(&self, link: &Link) {
        (self.run)(link);
    }

    fn of<M: Method>(
        params: M::Params,
        then: impl Fn(Result<M::Answer, Problem>) -> News + Copy + Send + Sync + 'static,
    ) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self { name: M::NAME, run: Arc::new(move |link| link.ask::<M>(params.clone(), then)) }
    }

    /// Asks what a page shows.
    pub fn learn<M: Method>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::of::<M>(params, |answer| News::Learned(Fact::of::<M>(answer)))
    }

    /// The same of a mochi: nobody hears it once the person is with another.
    pub fn about<M: Method>(mochi: MochiId, params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::of::<M>(params, move |answer| News::Learned(Fact { about: Some(mochi), ..Fact::of::<M>(answer) }))
    }
}

impl Order {
    /// Has the core do something, whose effect comes as events.
    pub fn tell<M: Method>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::Errand(Errand::of::<M>(params, |answer| News::or_refused(answer, |_| News::Done)))
    }

    /// Has it do something that no event tells, then asks again for what the page shows.
    pub fn change<M: Method>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::Errand(Errand::of::<M>(params, |answer| News::or_refused(answer, |_| News::Stale)))
    }

    /// A step of the sign-in of an MCP server.
    pub fn sign<M: Method<Answer = SignIn>>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::Errand(Errand::of::<M>(params, |answer| News::or_refused(answer, |sign| News::Sign(sign, true))))
    }

    pub fn learn<M: Method>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::Errand(Errand::learn::<M>(params))
    }
}
