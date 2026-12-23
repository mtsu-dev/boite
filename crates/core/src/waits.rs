//! Agents that wait for a person to answer a card.
//!
//! The journal says how a card closed. This says when to look, and whether somebody still waits for it: a card that
//! nobody waits for has no reason to stay open.

use crate::{App, error::Result, store::View};
use api::RequestId;
use parking_lot::Mutex;
use std::pin::pin;
use tokio::sync::Notify;

pub struct Waits<Id = RequestId> {
    /// The cards that are waited for: each as often as somebody does.
    cards: Mutex<Vec<Id>>,
    /// Rung when a card closes.
    closed: Notify,
}

impl<Id> Default for Waits<Id> {
    fn default() -> Self {
        Self { cards: Mutex::default(), closed: Notify::new() }
    }
}

impl<Id: Clone + PartialEq> Waits<Id> {
    /// Waits until `outcome` finds how this card closed, or until `end`. Gives with it whether nobody waits for the
    /// card any more.
    pub async fn wait<T>(
        &self,
        app: &'static App,
        card: Id,
        end: impl Future<Output = ()>,
        outcome: impl Fn(&View) -> Result<Option<T>>,
    ) -> Result<(Option<T>, bool)> {
        let mut end = pin!(end);
        self.cards.lock().push(card.clone());
        let found = loop {
            let mut closed = pin!(self.closed.notified());
            closed.as_mut().enable();
            match app.read(&outcome) {
                Ok(None) => {}
                found => break found,
            }
            tokio::select! {
                () = closed => {}
                () = &mut end => break Ok(None),
            }
        };
        let mut cards = self.cards.lock();
        let own = cards.iter().position(|waited| *waited == card);
        own.map(|own| cards.swap_remove(own));
        Ok((found?, !cards.contains(&card)))
    }

    /// One closed.
    pub fn ring(&self) {
        self.closed.notify_waiters();
    }
}
