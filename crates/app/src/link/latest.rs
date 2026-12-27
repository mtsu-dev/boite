//! What is asked again each time it changes. The core takes longer over some questions than over others, so the answer to
//! an earlier one can come after that of a later one, and says what was there before.

use crate::{facts::Mark, store::News};
use api::{Method, Problem};
use std::{
    any::TypeId,
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// By what was asked, the question whose answer was heard last.
#[derive(Clone, Default)]
pub struct Latest(Arc<Mutex<HashMap<(TypeId, String), Mark>>>);

impl Latest {
    /// What to do with the answer to what is asked now, unless a later question about the same is answered first.
    pub fn only<M: Method>(
        &self,
        what: String,
        then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
    ) -> impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static {
        let (Self(all), asked) = (self.clone(), Mark::next());
        move |answer| {
            let mut heard = all.lock().unwrap_or_else(PoisonError::into_inner);
            let last = heard.entry((TypeId::of::<M>(), what)).or_insert(asked);
            if asked < *last {
                return News::Inside;
            }
            *last = asked;
            drop(heard);
            then(answer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Latest;
    use crate::store::News;
    use api::{Problem, questions::List};

    #[test]
    fn an_answer_that_comes_after_that_of_a_later_question_is_not_heard() {
        let latest = Latest::default();
        let asks = |what: &str| latest.only::<List>(what.into(), |_| News::Done);
        let is_heard = |then: Box<dyn FnOnce(Result<_, Problem>) -> News>| matches!(then(Ok(Vec::new())), News::Done);
        let [first, other, second, third] = ["one", "two", "one", "one"].map(|what| Box::new(asks(what)));
        assert!(is_heard(second), "the later answer comes first");
        assert!(!is_heard(first), "the one before it says what was there before");
        assert!(is_heard(other), "another question has its own answer");
        assert!(is_heard(third), "and so does the next one");
    }
}
