//! The notifications of the system. They are shown from a thread of their own, begun with the first one: the service
//! that shows them can take its time.

use super::{Desk, Errand, Heard, Hears};
use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

#[cfg(target_os = "linux")]
#[path = "system/linux.rs"]
mod shows;
#[cfg(target_os = "macos")]
#[path = "system/macos.rs"]
mod shows;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod shows;

pub fn desk() -> Desk {
    let mut way: Option<Sender<Errand>> = None;
    Box::new(move |errand, hears| {
        if way.is_none() && errand == Errand::Count(0) {
            return;
        }
        let way = way.get_or_insert_with(|| {
            let (way, errands) = channel();
            let hears = hears.clone();
            let _ = thread::Builder::new().name("notices".into()).spawn(move || run(&errands, &hears));
            way
        });
        let _ = way.send(errand);
    })
}

/// Until the window goes. The service is looked for again at each errand while there is none.
fn run(errands: &Receiver<Errand>, hears: &Hears) {
    let mut service = None;
    while let Ok(errand) = errands.recv() {
        let matters = matches!(errand, Errand::Show(_) | Errand::Try);
        // One that went away since may have come back.
        let done = (0..2).any(|_| {
            if service.is_none() {
                service = shows::Service::reach(hears);
            }
            let done = service.as_mut().is_some_and(|service| service.run(&errand).is_some());
            if !done {
                service = None;
            }
            done
        });
        if matters && !done {
            hears(Heard::Unable);
        }
    }
}
