//! Reads the dictionaries of the system, beside the window: they take a moment to open, and to say what is meant.

#[cfg_attr(any(windows, target_os = "macos"), path = "system.rs")]
#[cfg_attr(target_arch = "wasm32", path = "../browser/book.rs")]
#[cfg_attr(not(any(windows, target_os = "macos", target_arch = "wasm32")), path = "files.rs")]
mod book;

use crate::tasks;
use book::Book;
use egui::Context;
use std::sync::mpsc::{Receiver, Sender, channel};

/// How many words are offered in the place of a wrong one, and how many languages a person writes in.
const IDEAS: usize = 5;
const LANGUAGES: usize = 4;

pub(super) enum Ask {
    Known(Vec<String>),
    Ideas(String),
}

pub(super) enum Said {
    Known(Vec<(String, bool)>),
    Ideas(String, Vec<String>),
}

pub(super) struct Reader {
    pub french: bool,
    ask: Sender<Ask>,
    said: Receiver<Said>,
}

impl Reader {
    /// It ends with what asks it, or at once when the language of the window has no dictionary here: every word would
    /// be wrong.
    pub fn start(ctx: &Context, french: bool) -> Self {
        let ((ask, asks), (tell, said)) = (channel(), channel());
        let ctx = ctx.clone();
        let read = move || {
            let languages = languages(french, sys_locale::get_locales());
            let Some(first) = Book::open(&languages[0]) else { return };
            let others = languages[1..].iter().filter_map(|language| Book::open(language));
            let books: Vec<Book> = std::iter::once(first).chain(others).collect();
            for ask in asks {
                let said = match ask {
                    Ask::Known(words) => Said::Known(words.into_iter().map(|word| known(&books, word)).collect()),
                    Ask::Ideas(word) => {
                        let mut ideas = Vec::new();
                        for idea in books.iter().flat_map(|book| book.ideas(&word).into_iter().take(IDEAS)) {
                            if !ideas.contains(&idea) {
                                ideas.push(idea);
                            }
                        }
                        ideas.truncate(IDEAS);
                        Said::Ideas(word, ideas)
                    }
                };
                if tell.send(said).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        };
        // Without it nothing is underlined, which harms nobody.
        let _ = tasks::apart("spelling", read);
        Self { french, ask, said }
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }

    pub fn hear(&self) -> Option<Said> {
        self.said.try_recv().ok()
    }
}

/// The language of the window, those of the system, then English, that everybody writes some of here.
fn languages(french: bool, system: impl Iterator<Item = String>) -> Vec<String> {
    let (own, usual) = if french { ("fr", "fr-FR") } else { ("en", "en-US") };
    let is = |tag: &str, language: &str| tag.split(['-', '_']).next() == Some(language);
    let mut all: Vec<String> = Vec::new();
    for tag in system.filter(|tag| tag.starts_with(|letter: char| letter.is_ascii_lowercase())) {
        if !all.contains(&tag) {
            all.push(tag);
        }
    }
    all.sort_by_key(|tag| !is(tag, own));
    if !all.first().is_some_and(|tag| is(tag, own)) {
        all.insert(0, usual.into());
    }
    all.truncate(LANGUAGES);
    if !all.iter().any(|tag| is(tag, "en")) {
        all.push("en-US".into());
    }
    all
}

/// A word is right in any of them, whole or in its parts: "l'eau", "bleu-vert".
fn known(books: &[Book], word: String) -> (String, bool) {
    let has = |word: &str| books.iter().any(|book| book.has(word));
    let mut parts = word.split(['\'', '-']).filter(|part| !part.is_empty());
    let joined = word.contains(['\'', '-']);
    let right = has(&word) || joined && parts.all(|part| part.chars().count() <= 2 || has(part));
    (word, right)
}

#[cfg(test)]
mod tests {
    use super::languages;

    #[test]
    fn the_language_of_the_window_goes_first() {
        let of = |french, system: &[&str]| languages(french, system.iter().map(|tag| (*tag).to_string()));
        assert_eq!(of(true, &["en-GB", "fr-CA"]), ["fr-CA", "en-GB"]);
        assert_eq!(of(true, &["de-DE"]), ["fr-FR", "de-DE", "en-US"]);
        assert_eq!(of(false, &["C"]), ["en-US"]);
    }
}
