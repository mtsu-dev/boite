//! The spell checker of Windows or of macOS.

use spellkit::Checker;

pub(super) struct Book(Checker);

impl Book {
    pub fn open(language: &str) -> Option<Self> {
        Checker::with_locale(language).ok().map(Self)
    }

    pub fn has(&self, word: &str) -> bool {
        self.0.check(word).next().is_none()
    }

    pub fn ideas(&self, word: &str) -> Vec<String> {
        self.0.suggest(word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checker_of_the_system_knows_a_word_and_offers_one_for_another() {
        let Some(book) = Book::open("en-US") else {
            eprintln!("skipped: no English here, only {:?}", Checker::available_locales());
            return;
        };
        assert!(book.has("window") && !book.has("windwo"));
        assert!(book.ideas("windwo").contains(&"window".into()));
    }
}
