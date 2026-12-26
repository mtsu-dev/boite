//! How long the other side of a connection has said nothing. It is asked whether it still is there only once that lasts:
//! a phone's radio stays up for about ten seconds after each frame, and one that talks by itself needs no asking.

use futures_util::{Stream, StreamExt};
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, sleep_until};

/// Since when the other side has said nothing, and was asked nothing.
#[derive(Clone)]
pub struct Quiet(Arc<Mutex<Instant>>);

impl Quiet {
    /// Between the things that come `from` there, whoever reads them.
    pub fn of<T>(from: impl Stream<Item = T> + Unpin) -> (Self, impl Stream<Item = T> + Unpin) {
        let quiet = Self(Arc::new(Mutex::new(Instant::now())));
        let heard = quiet.clone();
        (quiet, from.inspect(move |_| heard.starts_over()))
    }

    /// The other side spoke, or is asked now.
    pub fn starts_over(&self) {
        *self.0.lock() = Instant::now();
    }

    /// Until it has lasted for so long.
    pub async fn lasts(&self, long: Duration) {
        loop {
            let over = *self.0.lock() + long;
            if over <= Instant::now() {
                return;
            }
            sleep_until(over).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{
        FutureExt,
        future::{self, Either, select},
        stream,
    };
    use std::pin::pin;
    use tokio::time::{advance, sleep};

    const LONG: Duration = Duration::from_secs(55);

    #[tokio::test(start_paused = true)]
    async fn who_speaks_is_not_asked() {
        let every = LONG - Duration::from_secs(7);
        let page = stream::unfold((), move |()| async move { Some((sleep(every).await, ())) });
        let (quiet, from) = Quiet::of(Box::pin(page));
        let heard = from.take(20).for_each(|()| future::ready(()));
        assert!(matches!(select(pin!(quiet.lasts(LONG)), heard).await, Either::Right(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn who_says_nothing_is_asked_once_for_each_silence() {
        let (quiet, _from) = Quiet::of(stream::pending::<()>());
        let began = Instant::now();
        for asked in 1..=3 {
            quiet.lasts(LONG).await;
            quiet.starts_over();
            assert_eq!(began.elapsed().as_secs(), LONG.as_secs() * asked);
        }
        advance(LONG - Duration::from_secs(1)).await;
        assert!(quiet.lasts(LONG).now_or_never().is_none());
    }
}
