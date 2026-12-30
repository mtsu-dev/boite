//! The files that a person chooses in the list of their phone, which gives what is in them and no place where they are.

use crate::{browser::java, files::Given, shown};
use std::{io, path::PathBuf, sync::Mutex};
use tokio::sync::oneshot::{Sender, channel};

static WAITS: Mutex<Option<Sender<Vec<Given>>>> = Mutex::new(None);

/// What was chosen, from the thread that read it.
pub fn came(all: Vec<Given>) {
    if let Some(waits) = WAITS.lock().ok().and_then(|mut waits| waits.take()) {
        let _ = waits.send(all);
    }
}

fn chosen(kind: &str, several: bool) -> impl Future<Output = Vec<Given>> + use<> {
    let (gives, given) = channel();
    if let Ok(mut waits) = WAITS.lock() {
        *waits = Some(gives);
    }
    if !java::chooses(kind, several) {
        came(Vec::new());
    }
    async { given.await.unwrap_or_default() }
}

/// What was dropped on the window: a phone has no such thing.
pub const fn lent() -> Vec<Given> {
    Vec::new()
}

/// Whether a folder can be chosen.
pub const FOLDERS: bool = false;

pub fn files() -> impl Future<Output = Vec<Given>> {
    chosen("*/*", true)
}

pub fn picture(_: &[&str]) -> impl Future<Output = Option<Option<Vec<u8>>>> + use<> {
    let chosen = chosen("image/*", false);
    async {
        chosen.await.into_iter().next().map(|given| match given {
            Given::Bytes(_, bytes) => Some(bytes),
            _ => None,
        })
    }
}

pub async fn folder() -> Option<PathBuf> {
    None
}

/// The name of what a person saves among their downloads.
pub struct Place(String);

pub async fn place(name: String) -> Option<Place> {
    Some(Place(name))
}

impl Place {
    pub async fn write(&self, bytes: &[u8]) -> io::Result<()> {
        shown::put(&self.0, bytes).map(drop)
    }
}
