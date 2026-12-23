//! The language of the window, which its texts are said in.

/// The language of the window.
pub struct Words {
    pub(crate) french: bool,
}

impl Words {
    /// The system's language when Boite speaks it, English otherwise.
    pub fn of_system() -> &'static Self {
        Self::of(&sys_locale::get_locale().unwrap_or_default())
    }

    pub fn of(locale: &str) -> &'static Self {
        if locale.starts_with("fr") { &Self { french: true } } else { &Self { french: false } }
    }

    pub(crate) fn either(&self, english: String, french: String) -> String {
        if self.french { french } else { english }
    }
}
