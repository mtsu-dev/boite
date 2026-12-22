//! What a page asked of the core, by the method that answers it. It is asked when the page opens and dropped when it
//! closes, but for what the foot of the list shows.

use crate::{app::Order, link::Link, store::News};
use api::{Method, Problem, accounts, installs, update};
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
    answer: Box<dyn Any + Send>,
}

impl Fact {
    pub fn of<M: Method>(answer: Result<M::Answer, Problem>) -> Self {
        Self { of: TypeId::of::<M>(), answer: Box::new(answer.map_err(|problem| problem.message)) }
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

    pub fn drop_pages(&mut self) {
        let stays = [TypeId::of::<accounts::Quotas>(), TypeId::of::<update::Get>(), TypeId::of::<installs::Updates>()];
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

    fn of<M: Method>(params: M::Params, then: fn(Result<M::Answer, Problem>) -> News) -> Self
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

    pub fn learn<M: Method>(params: M::Params) -> Self
    where
        M::Params: Clone + Sync,
    {
        Self::Errand(Errand::learn::<M>(params))
    }
}
