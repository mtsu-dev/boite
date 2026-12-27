//! What a person wrote in the panel and did not send: to a council, or as a task to add. It stays while they look
//! elsewhere, and the window writes it down when it is left.

use egui::mutex::Mutex;
use std::{collections::BTreeMap, sync::Arc};

/// The texts by where they were written.
#[derive(Clone, Default)]
pub struct Asides(Arc<Mutex<BTreeMap<String, String>>>);

impl Asides {
    pub fn new(all: BTreeMap<String, String>) -> Self {
        Self(Arc::new(Mutex::new(all)))
    }

    pub fn all(&self) -> BTreeMap<String, String> {
        self.0.lock().clone()
    }

    pub fn get(&self, place: &str) -> String {
        self.0.lock().get(place).cloned().unwrap_or_default()
    }

    /// Nothing is kept of an empty one.
    pub fn put(&self, place: String, text: &str) {
        let mut all = self.0.lock();
        if text.is_empty() {
            all.remove(&place);
        } else if all.get(&place).is_none_or(|kept| kept != text) {
            all.insert(place, text.into());
        }
    }
}
