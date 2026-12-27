//! The spell checker of Windows or of macOS.

use spellkit::Checker;

pub(super) struct Book(Checker);

impl Book {
    pub fn open(language: &str) -> Option<Self> {
        #[cfg(windows)]
        stay();
        Checker::with_locale(language).ok().map(Self)
    }

    pub fn has(&self, word: &str) -> bool {
        self.0.check(word).next().is_none()
    }

    pub fn ideas(&self, word: &str) -> Vec<String> {
        self.0.suggest(word)
    }
}

/// Lets Windows keep what it lent until the program ends. The checker gives its own share back when its thread ends:
/// if that was the last one, the system unloads what others still call, such as the clock of the time zones.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the system offers this only behind its C interface")]
fn stay() {
    static STAYS: std::sync::Once = std::sync::Once::new();
    STAYS.call_once(|| {
        // SAFETY: it takes nothing, and what it gives is never given back.
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
    });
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

    /// Without what `stay` does, the second question reads memory that is no more there.
    #[cfg(windows)]
    #[test]
    fn what_the_system_lent_stays_once_the_checker_is_gone() {
        let asked = std::thread::spawn(|| {
            let book = Book::open("en-US");
            (book.is_some(), iana_time_zone::get_timezone())
        });
        let (_, zone) = asked.join().unwrap();
        assert_eq!(iana_time_zone::get_timezone().unwrap(), zone.unwrap());
    }
}
