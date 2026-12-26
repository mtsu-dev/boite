//! The pictures of a tab as the core sends them, read away from the window. A page that does not change sends none.

use super::{Browser, LARGEST};
use crate::{
    panel::{Asks, Heard, Surface},
    pictures,
    store::News,
};
use api::{ThreadId, browser::Page};
use client::pictures::{Pictures, Said};
use egui::ColorImage;
use std::time::Duration;
use tokio::{
    runtime::Builder,
    sync::oneshot::{self, Receiver, Sender},
    time::sleep,
};

/// How long a page may wait for its picture, before it is known to be the last one with another title.
const SOON: Duration = Duration::from_millis(200);

/// Ends the stream once it is let go.
pub(super) type Held = Sender<()>;

/// Whom the pictures are for, and which run of them this is.
struct Viewer {
    thread: ThreadId,
    of: Surface,
    run: u64,
}

impl Viewer {
    /// `took` is let go unanswered when nobody looks any more.
    fn hears(&self, shown: Option<(Option<ColorImage>, Page)>, took: Sender<()>) -> News {
        let run = self.run;
        News::Panel(Heard {
            thread: self.thread,
            of: self.of.clone(),
            then: Box::new(move |pane, asks| {
                let Some(pane) = pane.downcast_mut::<Browser>().filter(|pane| pane.run == run) else { return };
                match shown {
                    Some((image, page)) => pane.frames(image, page),
                    None => pane.again(asks),
                }
                let _ = took.send(());
            }),
        })
    }
}

/// Follows the stream at `path`, unless the core is away.
pub(super) fn follow(path: String, run: u64, asks: &Asks) -> Option<Held> {
    let end = asks.store.endpoint.clone()?;
    let viewer = Viewer { thread: asks.thread, of: asks.of.clone(), run };
    let (held, gone) = oneshot::channel();
    asks.link.along(move |tell| {
        let Ok(runtime) = Builder::new_current_thread().enable_all().build() else { return };
        runtime.block_on(async {
            let read = async {
                if let Ok(stream) = Pictures::open(&end.host, end.port, &path).await {
                    read(stream, &viewer, tell).await?;
                }
                Some(())
            };
            let over = tokio::select! {
                over = read => over,
                _ = gone => None,
            };
            if over.is_some() {
                tell(viewer.hears(None, oneshot::channel().0));
            }
        });
    });
    Some(held)
}

/// Until the core ends it, or `None` when nobody looks any more.
async fn read(mut stream: Pictures, viewer: &Viewer, tell: &dyn Fn(News)) -> Option<()> {
    let (mut page, mut waits, mut drew) = (None::<Page>, false, false);
    loop {
        let (took, taken): (Sender<()>, Receiver<()>) = oneshot::channel();
        tokio::select! {
            () = sleep(SOON), if waits && drew => {
                tell(viewer.hears(Some((None, page.clone()?)), took));
                taken.await.ok()?;
                waits = false;
            }
            said = stream.next() => match said {
                Some(Said::Page(next)) => (page, waits) = (Some(next), true),
                Some(Said::Picture(jpeg)) => {
                    // The next one is sent once the window has this one: a slow window skips some and is never late.
                    if let Some(image) = pictures::read(&jpeg, LARGEST) {
                        tell(viewer.hears(Some((Some(image), page.clone()?)), took));
                        taken.await.ok()?;
                        drew = true;
                    }
                    waits = false;
                    if stream.taken().await.is_err() {
                        return Some(());
                    }
                }
                None => return Some(()),
            }
        }
    }
}
