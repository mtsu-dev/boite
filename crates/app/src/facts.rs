//! What a page asked of the core, by the method that answers it. It is asked when the page opens and dropped when it
//! closes, but for what the foot of the list shows.

use api::{
    Json, Method, MochiId, Problem, accounts, announcements, contacts, group, incidents, installs, logs, mochis,
    policy, update,
};
use serde::de::DeserializeOwned;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

/// One question or one request, where the same method has several: its answer is not taken for that of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mark(u64);

impl Mark {
    pub fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Relaxed))
    }
}

#[derive(Default)]
pub struct Facts {
    all: HashMap<(TypeId, Option<Mark>), Kept>,
    /// Whether the core took what was sent under a mark. It outlives the page: what was sent there is still being done.
    taken: HashMap<Mark, bool>,
    /// How many answers came.
    pub came: u64,
    /// How many times a page was left: what a person had in hand on it is of that age.
    pub age: u64,
}

struct Kept {
    asked: Option<Mark>,
    answer: Box<dyn Any + Send>,
}

/// The answer of a method, or why there is none.
pub struct Fact {
    of: TypeId,
    to: Option<Mark>,
    /// When it was asked for, unless the core said it by itself.
    asked: Option<Mark>,
    /// The mochi it says something of, when only its own pages show it.
    pub about: Option<MochiId>,
    answer: Box<dyn Any + Send>,
    /// The method that ended with it, when it says what another one asks, and whether it did what it is for.
    end: Option<(TypeId, bool)>,
}

impl Fact {
    /// What it says, when it is the answer of this method.
    pub fn read<M: Method>(&self) -> Option<&M::Answer> {
        self.answer.downcast_ref::<Result<M::Answer, Problem>>().filter(|_| self.of == TypeId::of::<M>())?.as_ref().ok()
    }

    pub fn of<M: Method>(answer: Result<M::Answer, Problem>) -> Self {
        Self { of: TypeId::of::<M>(), to: None, asked: None, about: None, end: None, answer: Box::new(answer) }
    }

    /// Of an answer that is a record, which is read only once.
    pub fn record<M: Method<Answer = Json<T>>, T: DeserializeOwned + Send + 'static>(
        answer: Result<Json<T>, Problem>,
    ) -> Self {
        let read = answer.map_err(|problem| problem.message);
        let read = read.and_then(|record| record.read().map_err(|error| error.to_string()));
        Self { of: TypeId::of::<M>(), to: None, asked: None, about: None, end: None, answer: Box::new(read) }
    }

    pub fn about(self, mochi: MochiId) -> Self {
        Self { about: Some(mochi), ..self }
    }

    pub fn to(self, mark: Mark) -> Self {
        Self { to: Some(mark), ..self }
    }

    pub fn asked(self, asked: Mark) -> Self {
        Self { asked: Some(asked), ..self }
    }

    pub fn ends<M: Method>(self, well: bool) -> Self {
        Self { end: Some((TypeId::of::<M>(), well)), ..self }
    }
}

impl Facts {
    /// Whether it was asked for before what is known: the core takes longer over some than over others, and this one
    /// says what was there before.
    pub fn is_late(&self, fact: &Fact) -> bool {
        let known = self.all.get(&(fact.of, fact.to)).and_then(|known| known.asked);
        known.zip(fact.asked).is_some_and(|(known, asked)| asked < known)
    }

    pub fn keep(&mut self, fact: Fact) {
        let is_late = self.is_late(&fact);
        self.came += 1;
        if let Some((of, well)) = fact.end {
            self.all.insert((of, None), Kept { asked: None, answer: Box::new(well) });
        }
        if !is_late {
            self.all.insert((fact.of, fact.to), Kept { asked: fact.asked, answer: fact.answer });
        }
    }

    /// Nothing until the core answered.
    pub fn of<M: Method>(&self) -> Option<Result<&M::Answer, &str>> {
        self.find::<M>(None)
    }

    /// The same of what was asked under this mark.
    pub fn to<M: Method>(&self, mark: Mark) -> Option<Result<&M::Answer, &str>> {
        self.find::<M>(Some(mark))
    }

    fn find<M: Method>(&self, to: Option<Mark>) -> Option<Result<&M::Answer, &str>> {
        let answer = self.all.get(&(TypeId::of::<M>(), to))?.answer.downcast_ref::<Result<M::Answer, Problem>>()?;
        Some(answer.as_ref().map_err(|problem| &*problem.message))
    }

    /// Why what was sent under this mark was refused, with what the core says of it beside its words.
    pub fn refusal<M: Method>(&self, mark: Mark) -> Option<&Problem> {
        let answer =
            self.all.get(&(TypeId::of::<M>(), Some(mark)))?.answer.downcast_ref::<Result<M::Answer, Problem>>()?;
        answer.as_ref().err()
    }

    pub fn settle(&mut self, mark: Mark, taken: bool) {
        self.taken.insert(mark, taken);
    }

    /// Whether the core took what was sent under this mark, once it answered.
    pub fn taken(&self, mark: Mark) -> Option<bool> {
        self.taken.get(&mark).copied()
    }

    /// The answer of a method that was kept as a record.
    pub fn record<M: Method<Answer = Json<T>>, T: 'static>(&self) -> Option<Result<&T, &str>> {
        let answer = self.all.get(&(TypeId::of::<M>(), None))?.answer.downcast_ref::<Result<T, String>>()?;
        Some(answer.as_ref().map_err(|reason| &**reason))
    }

    /// The answer when there is one.
    pub fn known<M: Method>(&self) -> Option<&M::Answer> {
        self.of::<M>()?.ok()
    }

    /// Whether a method did what it is for, once it ended.
    pub fn ended<M: Method>(&self) -> Option<bool> {
        self.all.get(&(TypeId::of::<M>(), None))?.answer.downcast_ref().copied()
    }

    /// What was shown once, such as a key.
    pub fn forget<M: Method>(&mut self) {
        self.all.remove(&(TypeId::of::<M>(), None));
    }

    pub fn drop_pages(&mut self) {
        let stays = [
            // It lets a device in until it ends or a person ends it, which they do where it shows.
            TypeId::of::<group::AddDevice>(),
            TypeId::of::<group::Get>(),
            TypeId::of::<accounts::Quotas>(),
            TypeId::of::<update::Get>(),
            TypeId::of::<update::GetApp>(),
            // What was asked of the app of another machine goes on whatever the page.
            TypeId::of::<update::Everything>(),
            TypeId::of::<installs::Updates>(),
            TypeId::of::<mochis::Get>(),
            TypeId::of::<policy::Get>(),
            // Whoever reported one is told of it when they come back.
            TypeId::of::<incidents::Create>(),
            TypeId::of::<logs::Issue>(),
            TypeId::of::<announcements::List>(),
            // A link that was made is shown to who comes back for it, and so are the words of who was joined.
            TypeId::of::<contacts::Invite>(),
            TypeId::of::<contacts::Join>(),
        ];
        self.age += 1;
        self.all.retain(|(of, _), _| stays.contains(of));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::files::Locate;

    #[test]
    fn an_answer_that_a_later_one_overtook_is_not_what_is_known() {
        let said = |text: &str| Fact::of::<Locate>(Ok(vec![text.to_string()]));
        let known = |facts: &Facts| facts.known::<Locate>().unwrap()[0].clone();
        let (early, late) = (Mark::next(), Mark::next());
        let mut facts = Facts::default();
        facts.keep(said("there").asked(late));
        facts.keep(said("on its way").asked(early));
        assert_eq!((known(&facts), facts.came), ("there".to_string(), 2));
        // What the core says by itself is news whenever it comes, and so is what is asked for after it.
        facts.keep(said("told"));
        assert_eq!(known(&facts), "told");
        facts.keep(said("asked again").asked(early));
        assert_eq!(known(&facts), "asked again");
    }
}
