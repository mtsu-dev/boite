//! The button of a mouse that a viewer keeps down in a page. Nobody else would let go of it once they left.

use crate::{App, hub::ClientId};
use ::browser::Tab;
use api::{
    ThreadId,
    browser::{Gesture, Point, PointerAction},
};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::oneshot;

type Viewer = (ClientId, ThreadId);

#[derive(Default)]
pub struct Presses(HashMap<Viewer, Press>);

pub struct Press {
    tab: Arc<Tab>,
    /// Where the mouse was last, in a picture of this size.
    at: Point,
    size: (u32, u32),
    /// Its end is the end of the watch over the viewer.
    _held: oneshot::Sender<()>,
}

impl Press {
    /// A page that is gone has nothing to let go of.
    pub async fn let_go(self) {
        let (width, height) = self.size;
        let up = Gesture::Pointer { action: PointerAction::Up, at: self.at, width, height, buttons: None };
        let _ = self.tab.gesture(&up, width, height).await;
    }
}

impl Presses {
    pub fn lift(&mut self, viewer: Viewer) -> Option<Press> {
        self.0.remove(&viewer)
    }

    /// The same, for a button that is down in another tab than this one.
    pub fn lift_elsewhere(&mut self, viewer: Viewer, tab: &Tab) -> Option<Press> {
        self.0.get(&viewer).is_some_and(|press| press.tab.id != tab.id).then(|| self.lift(viewer)).flatten()
    }
}

/// Remembers what a viewer did with the button, once the page knows of it: they may have left meanwhile.
pub fn follow(app: &'static App, viewer: Viewer, tab: &Arc<Tab>, input: Gesture) {
    let Gesture::Pointer { action, at, width, height, buttons } = input else { return };
    let left = app.hub.lock().departure(viewer.0);
    let mut presses = app.browsers.presses.lock();
    match action {
        PointerAction::Up => drop(presses.lift(viewer)),
        PointerAction::Move => {
            if let Some(press) = presses.0.get_mut(&viewer).filter(|_| buttons == Some(1)) {
                (press.at, press.size) = (at, (width, height));
            }
        }
        PointerAction::Down => {
            let (held, lifted) = oneshot::channel();
            presses.0.insert(viewer, Press { tab: tab.clone(), at, size: (width, height), _held: held });
            host::task::spawn(async move {
                tokio::select! {
                    _ = lifted => return,
                    () = left => {}
                }
                let press = app.browsers.presses.lock().lift(viewer);
                if let Some(press) = press {
                    press.let_go().await;
                }
            });
        }
    }
}
