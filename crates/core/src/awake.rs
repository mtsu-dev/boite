//! The machine does not fall asleep while agents work.
//!
//! The [round of the agents](crate::resources::start) says whether one does. A turn that waits for a person is not
//! work, so a question nobody answers does not keep a laptop awake. What holds the machine is [`host::Awake`].

use crate::{App, error::log, router::Routes};
use api::trace::{KeepAwake, Vigil};
use host::Awake;
use std::{env, mem::replace, time::Duration};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

/// How long after the last turn the machine may sleep again: the next one often follows.
const REST: Duration = Duration::from_secs(5);

pub struct Wake {
    /// Whether agents work, and the person wants them not to be put to sleep.
    pub wanted: watch::Sender<bool>,
    vigil: watch::Sender<Vigil>,
}

impl Default for Wake {
    fn default() -> Self {
        let available = env::var_os("BOITE_KEEP_AWAKE").is_none_or(|told| told != "0") && Awake::is_possible();
        Self { wanted: watch::Sender::new(false), vigil: watch::Sender::new(Vigil { held: false, available }) }
    }
}

impl Wake {
    pub fn vigil(&self) -> Vigil {
        *self.vigil.borrow()
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<KeepAwake>(|view, _| Ok(view.app.wake.vigil()));
}

pub fn start(app: &'static App) {
    let Wake { wanted, vigil } = &app.wake;
    let mut wanted = wanted.subscribe();
    if !vigil.borrow().available {
        return;
    }
    host::task::spawn(async move {
        let mut is_refused = false;
        while wanted.wait_for(|wanted| *wanted).await.is_ok() {
            let Some(mut awake) = Awake::hold().await else {
                if !replace(&mut is_refused, true) {
                    log!("this machine refuses to be kept awake: it may fall asleep while agents work");
                }
                vigil.send_replace(Vigil { held: false, available: false });
                // Asked again with the next work, or once the person turned it off and on.
                let _ = wanted.wait_for(|wanted| !wanted).await;
                continue;
            };
            is_refused = false;
            vigil.send_replace(Vigil { held: true, available: true });
            tokio::select! {
                () = rested(&mut wanted) => {}
                () = awake.lost() => {
                    log!("what kept this machine awake was ended");
                    sleep(REST).await;
                }
            }
            vigil.send_replace(Vigil { held: false, available: true });
        }
    });
}

/// Once nothing has worked for a while.
async fn rested(wanted: &mut watch::Receiver<bool>) {
    while wanted.wait_for(|wanted| !wanted).await.is_ok() {
        if timeout(REST, wanted.wait_for(|wanted| *wanted)).await.is_err() {
            return;
        }
    }
}
