//! The pictures of a tab as the core sends them, read away from the window. A page that does not change sends none.

use super::{Browser, LARGEST};
use crate::{
    panel::{Asks, Heard, Surface},
    pictures,
    store::News,
    tasks::{self, sleep},
};
use api::{ThreadId, browser::Page, core::Endpoint};
use client::pictures::{Pictures, Said};
use egui::ColorImage;
use std::time::Duration;
use tokio::sync::{
    oneshot::{self, Receiver, Sender},
    watch,
};

/// How long a page may wait for its picture, before it is known to be the last one with another title.
const SOON: Duration = Duration::from_millis(200);

/// Ends the stream once it is let go.
pub(super) struct Held {
    _held: Sender<()>,
    wide: watch::Sender<u32>,
}

impl Held {
    /// The next pictures are as wide as this.
    pub fn widen(&self, wide: u32) {
        self.wide.send_if_modified(|now| std::mem::replace(now, wide) != wide);
    }
}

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
                    Some((image, page)) => pane.frames(image, page, asks),
                    None => pane.again(asks),
                }
                let _ = took.send(());
            }),
        })
    }
}

/// Follows the stream at `path`, unless the core is away.
pub(super) fn follow(path: String, (run, wide): (u64, u32), asks: &Asks) -> Option<Held> {
    let end = asks.store.endpoint.clone()?;
    let path = asks.link.path(&path);
    let viewer = Viewer { thread: asks.thread, of: asks.of.clone(), run };
    let (held, gone) = oneshot::channel();
    let (wide, mut wider) = watch::channel(wide);
    let tell = asks.link.newsman();
    tasks::later(move || async move {
        let read = async {
            if let Ok(stream) = open(&end, &path).await {
                read(stream, &viewer, &tell, &mut wider).await?;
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
    Some(Held { _held: held, wide })
}

#[cfg(not(target_arch = "wasm32"))]
async fn open(end: &Endpoint, path: &str) -> anyhow::Result<Pictures> {
    Pictures::open(&end.host, end.port, path).await
}

#[cfg(target_arch = "wasm32")]
async fn open(_: &Endpoint, path: &str) -> anyhow::Result<Pictures> {
    Pictures::open(&crate::browser::origin(), path).await
}

/// Until the core ends it, or `None` when nobody looks any more.
async fn read(
    mut stream: Pictures,
    viewer: &Viewer,
    tell: &dyn Fn(News),
    wide: &mut watch::Receiver<u32>,
) -> Option<()> {
    let (mut page, mut waits, mut drew) = (None::<Page>, false, false);
    loop {
        let (took, taken): (Sender<()>, Receiver<()>) = oneshot::channel();
        tokio::select! {
            () = sleep(SOON), if waits && drew => {
                tell(viewer.hears(Some((None, page.clone()?)), took));
                taken.await.ok()?;
                waits = false;
            }
            Ok(()) = wide.changed() => {
                let wide = *wide.borrow_and_update();
                if stream.widen(wide).await.is_err() {
                    return Some(());
                }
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
