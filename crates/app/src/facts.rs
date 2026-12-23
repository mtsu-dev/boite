//! What a page asked of the core, by the method that answers it. It is asked when the page opens and dropped when it
//! closes, but for what the foot of the list shows.

use api::{Method, MochiId, Problem, accounts, installs, mochis, update};
use std::{
    any::{Any, TypeId},
    collections::HashMap,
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

    pub fn about(self, mochi: MochiId) -> Self {
        Self { about: Some(mochi), ..self }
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
