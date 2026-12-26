//! An install and an uninstall have a plugin for themselves; everything else that works with it may share it.

use crate::{
    App,
    error::{Result, refuse},
};
use std::collections::{HashMap, hash_map::Entry};

#[derive(Clone, Copy)]
pub enum Act {
    Install,
    Uninstall,
}

impl Act {
    fn name(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Uninstall => "uninstall",
        }
    }
}

pub enum Hold {
    Alone(Act),
    Shared(usize),
}

pub type Holds = HashMap<String, Hold>;

/// Gives the plugin back once it is dropped.
pub struct Held {
    app: &'static App,
    id: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        let holds = &mut self.app.plugins.lock().holds;
        match holds.get_mut(&self.id) {
            Some(Hold::Shared(many @ 2..)) => *many -= 1,
            _ => drop(holds.remove(&self.id)),
        }
    }
}

/// `before` ends the refusal: "installing".
pub fn alone(app: &'static App, id: &str, act: Act, before: &str) -> Result<Held> {
    match app.plugins.lock().holds.entry(id.into()) {
        Entry::Vacant(free) => drop(free.insert(Hold::Alone(act))),
        Entry::Occupied(held) => {
            let by = match held.get() {
                Hold::Alone(act) => act.name(),
                Hold::Shared(_) => "command",
            };
            refuse!(
                { "says": "plugin-busy-before", "before": before, "id": id, "operation": by },
                "Wait for the current plugin operation before {before}."
            )
        }
    }
    Ok(Held { app, id: id.into() })
}

pub fn shared(app: &'static App, id: &str) -> Result<Held> {
    match app.plugins.lock().holds.entry(id.into()).or_insert(Hold::Shared(0)) {
        Hold::Shared(many) => *many += 1,
        Hold::Alone(act) => {
            let act = act.name();
            refuse!({ "says": "plugin-busy", "id": id, "operation": act }, "Wait for {id} to be {act}ed.")
        }
    }
    Ok(Held { app, id: id.into() })
}
