//! Commands that wait for something the agents here do: a child that ends, a letter, a step at work.

use crate::error::Result;
use std::{pin::pin, time::Duration};
use tokio::{
    sync::Notify,
    time::{Instant, timeout_at},
};

#[derive(Default)]
pub struct Stirred(Notify);

impl Stirred {
    /// Somebody did something: whoever waits looks again.
    pub fn ring(&self) {
        self.0.notify_waiters();
    }

    /// Looks, and again at each ring, until `look` says that it is over or `patience` ran out. Gives what it saw last,
    /// and whether it was over.
    pub async fn watch<T>(&self, patience: Duration, mut look: impl FnMut() -> Result<(T, bool)>) -> Result<(T, bool)> {
        let end = Instant::now() + patience;
        loop {
            // Before looking, or what happens in between would be missed.
            let mut rung = pin!(self.0.notified());
            rung.as_mut().enable();
            let (seen, is_over) = look()?;
            if is_over || timeout_at(end, rung).await.is_err() {
                return Ok((seen, is_over));
            }
        }
    }
}
