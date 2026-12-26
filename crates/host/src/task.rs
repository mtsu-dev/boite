//! Tasks of tokio, each behind one pointer, and what each answers behind another.
//!
//! `tokio::spawn` compiles all that runs a task, some 4 KB, for each future it is given, and twice when it cannot tell
//! how large that one is; and again for each type of answer. Here they are all of one type, and a [`Task`] knows what
//! its own will answer.

use futures_util::FutureExt;
use std::{
    any::Any,
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::task::{AbortHandle, JoinError, JoinHandle};

type Answer = Box<dyn Any + Send>;

/// A task under way, which goes on when this is dropped.
pub struct Task<T>(JoinHandle<Answer>, PhantomData<fn() -> T>);

impl<T> Task<T> {
    pub fn abort(&self) {
        self.0.abort();
    }

    pub fn abort_handle(&self) -> AbortHandle {
        self.0.abort_handle()
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }
}

impl<T: 'static> Future for Task<T> {
    type Output = Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context) -> Poll<Self::Output> {
        let ended = Pin::new(&mut self.0).poll(context);
        ended.map_ok(|answer| *answer.downcast().expect("a task answers what its handle was made for"))
    }
}

type Run = Pin<Box<dyn Future<Output = Answer> + Send>>;
type Work = Box<dyn FnOnce() -> Answer + Send>;

fn boxed(answer: impl Send + 'static) -> Answer {
    Box::new(answer)
}

#[track_caller]
pub fn spawn<T: Send + 'static>(task: impl Future<Output = T> + Send + 'static) -> Task<T> {
    let task: Run = Box::pin(task.map(boxed));
    #[expect(clippy::disallowed_methods, reason = "this is where the others come")]
    Task(tokio::spawn(task), PhantomData)
}

#[track_caller]
pub fn spawn_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    let work: Work = Box::new(|| boxed(work()));
    #[expect(clippy::disallowed_methods, reason = "this is where the others come")]
    Task(tokio::task::spawn_blocking(work), PhantomData)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_task_answers_with_its_own_type_and_says_that_it_panicked_or_was_ended() {
        assert_eq!(spawn(async { 7_u8 }).await.unwrap(), 7);
        assert_eq!(spawn_blocking(|| "done").await.unwrap(), "done");
        assert!(spawn(async { panic!("on purpose") }).await.is_err_and(|error: JoinError| error.is_panic()));
        let waits = spawn(std::future::pending::<()>());
        assert!(!waits.is_finished());
        waits.abort();
        assert!(waits.await.unwrap_err().is_cancelled());
    }
}
