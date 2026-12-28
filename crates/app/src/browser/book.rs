//! The browser has the dictionaries, and underlines by itself in a field of its own.

pub(super) enum Book {}

impl Book {
    pub fn open(_: &str) -> Option<Self> {
        None
    }

    pub fn has(&self, _: &str) -> bool {
        match *self {}
    }

    pub fn ideas(&self, _: &str) -> Vec<String> {
        match *self {}
    }
}
