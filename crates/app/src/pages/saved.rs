//! A file that a page puts among the downloads, and what it says of it: that it is written, where it is, or why not.

use crate::{
    app::Order,
    ask::Ask,
    form::{Form, hand, keep},
    outside,
    sheet::Look,
    shown,
    store::News,
    texts::{SAVED_IN, SHOW_IN_FOLDER},
};
use api::Method;
use egui::Id;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

#[derive(Clone, Default)]
enum Step {
    #[default]
    Idle,
    Busy,
    Done(PathBuf),
    Failed(String),
}

/// How far the file is, which the answer of the core changes while the page is drawn.
#[derive(Clone, Default)]
pub struct Saved(Arc<Mutex<Step>>);

impl Saved {
    /// That of this name on the page, until the page is left.
    pub fn of(form: &Form, name: &str) -> Self {
        let id = Id::unique(("saved", name));
        let saved: Self = hand(form.ui.ctx(), form.view.store, id);
        keep(form.ui.ctx(), form.view.store, id, saved.clone());
        saved
    }

    fn now(&self) -> Step {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn put(&self, step: Step) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = step;
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.now(), Step::Busy)
    }

    /// Asks the core for something, and writes it down.
    pub fn save<M: Method<Params: Clone + Sync>>(
        &self,
        params: M::Params,
        name: &'static str,
        text: fn(M::Answer) -> String,
    ) -> Order {
        self.put(Step::Busy);
        let saved = self.clone();
        Order::Ask(Ask::of::<M>(params, move |answer| {
            let put = |answer| shown::put(name, text(answer).as_bytes()).map_err(|error| error.to_string());
            saved.put(match answer.map_err(|problem| problem.message).and_then(put) {
                Ok(path) => Step::Done(path),
                Err(why) => Step::Failed(why),
            });
            News::Done
        }))
    }

    /// Where it is, once it is there.
    pub fn show(&self, form: &mut Form) {
        let (set, words) = (form.view.set, form.view.set.words);
        match self.now() {
            Step::Idle | Step::Busy => {}
            Step::Failed(why) => form.note(&why, set.theme.danger),
            Step::Done(path) => {
                let said = words.fill(SAVED_IN, outside::told(&path));
                if form.button(&said, "", words.say(SHOW_IN_FOLDER), Look::Bare) {
                    form.orders.push(Order::Ask(Ask::by("show", move |link| outside::show(link, words, path.clone()))));
                }
            }
        }
    }
}
