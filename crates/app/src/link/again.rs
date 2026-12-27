//! What is asked again until there is something to draw: the window sleeps meanwhile.

use super::{Link, asked};
use crate::store::News;
use api::{Method, Problem};
use std::time::Duration;
use tokio::{
    select,
    sync::oneshot::{Sender, channel},
    time::sleep,
};

/// Ends the asking once it is let go.
pub struct Again {
    _held: Sender<()>,
}

impl Link {
    /// Asks after `first`, and again after what `wait` says of an answer. The first one that is not to wait after, or
    /// a refusal, goes to `then`.
    pub fn again<M: Method<Params: Clone + Send + 'static, Answer: Send + 'static>>(
        &self,
        (first, params): (Duration, M::Params),
        mut wait: impl FnMut(&M::Answer) -> Option<Duration> + Send + 'static,
        then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
    ) -> Again {
        let (held, mut gone) = channel();
        let (asks, french, news) = (self.asks.clone(), self.french.clone(), self.told.clone());
        self.runtime.spawn(async move {
            let mut next = first;
            loop {
                select! {
                    () = sleep(next) => {}
                    _ = &mut gone => return,
                }
                let (tell, told) = channel();
                let answers = move |answer| {
                    let _ = tell.send(answer);
                    News::Inside
                };
                let _ = asks.send(asked::<M>(french.clone(), params.clone(), answers));
                let told = select! {
                    told = told => told,
                    _ = &mut gone => return,
                };
                let Ok(answer) = told else { return };
                match answer.as_ref().ok().and_then(&mut wait) {
                    Some(time) => next = time,
                    None => return news.tell(then(answer)),
                }
            }
        });
        Again { _held: held }
    }
}
