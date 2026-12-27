//! The settings on their way to the core. It writes them whole, so each request has what the last one changed and waits
//! for its answer.

use super::Configured;
use crate::{app::Order, ask::Ask, facts::Mark, form::Form, link::Link, store::News};
use api::{
    Callers, Empty, Method,
    speech::{self, Config, Read, ReadConfig, Status},
};
use std::collections::VecDeque;

pub struct Configure;

impl Method for Configure {
    const NAME: &'static str = speech::Configure::NAME;
    const CALLERS: Callers = speech::Configure::CALLERS;
    type Params = Configured;
    type Answer = Status;
}

#[derive(Default)]
pub struct Sent {
    /// The first is with the core, and the others go after it.
    all: VecDeque<Configured>,
    /// What says that the core answered the first.
    mark: Option<Mark>,
    /// The core answered them all, and is asked what it has now.
    last: Option<Config>,
}

impl Sent {
    /// The settings as the person left them, until the core has said them again.
    pub fn config(&self) -> Option<Config> {
        self.all.back().map(|to| &to.config).or(self.last.as_ref()).cloned()
    }

    pub fn send(&mut self, orders: &mut Vec<Order>, to: Configured) {
        self.all.push_back(to);
        if self.all.len() == 1 {
            self.go(orders);
        }
    }

    fn go(&mut self, orders: &mut Vec<Order>) {
        let Some(to) = self.all.front().cloned() else { return };
        let mark = to.mark.unwrap_or_else(Mark::next);
        self.mark = Some(mark);
        orders.push(Order::hands::<Configure>(mark, to, |_| News::Done));
    }

    /// Goes on once the core answered. What it refused is said, and what was changed after may mend it.
    pub fn follow(&mut self, form: &mut Form) {
        if self.all.is_empty() {
            if form.view.store.facts.of::<ReadConfig>().is_some() {
                self.last = None;
            }
        } else if self.mark.is_some_and(|mark| form.view.store.facts.taken(mark).is_some()) {
            let done = self.all.pop_front();
            if !self.all.is_empty() {
                return self.go(form.orders);
            }
            self.last = done.map(|to| to.config);
            form.orders.push(Order::Unlearn(|facts| facts.forget::<ReadConfig>()));
            form.orders.extend([Order::learn::<Read>(Empty {}), Order::learn::<ReadConfig>(Empty {})]);
        }
    }

    /// The page closes: what waits for an answer goes now, as one.
    pub fn leave(&mut self, link: &Link) {
        let waits = std::mem::take(self).all.into_iter().skip(1).reduce(|before, to| Configured {
            groq_key: to.groq_key.or(before.groq_key),
            openrouter_key: to.openrouter_key.or(before.openrouter_key),
            ..to
        });
        if let Some(to) = waits {
            Ask::of::<Configure>(to, |answer| News::or_refused(answer, |_| News::Stale)).run(link);
        }
    }
}
