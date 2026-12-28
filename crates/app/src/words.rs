//! The language of the window, which its texts are said in.

use chrono::{DateTime, Local, NaiveTime};
use serde::{Deserialize, Serialize};

/// The language of the window.
pub struct Words {
    pub(crate) french: bool,
    hours: Hours,
}

/// How a person reads a clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hours {
    /// As the language has it.
    #[default]
    System,
    Twelve,
    TwentyFour,
}

const fn words(french: bool) -> [Words; 3] {
    [
        Words { french, hours: Hours::System },
        Words { french, hours: Hours::Twelve },
        Words { french, hours: Hours::TwentyFour },
    ]
}

static ENGLISH: [Words; 3] = words(false);
static FRENCH: [Words; 3] = words(true);

impl Words {
    /// The system's language when Boite speaks it, English otherwise.
    pub fn of_system() -> &'static Self {
        Self::of(&sys_locale::get_locale().unwrap_or_default())
    }

    pub fn of(locale: &str) -> &'static Self {
        if locale.starts_with("fr") { &FRENCH[0] } else { &ENGLISH[0] }
    }

    /// The same language with a clock.
    pub fn with(&self, hours: Hours) -> &'static Self {
        &(if self.french { &FRENCH } else { &ENGLISH })[hours as usize]
    }

    /// The time of a day on the clock of the person, as what was said has it: always as wide.
    pub fn time(&self, at: &DateTime<Local>) -> String {
        at.format(if self.is_twelve() { "%I:%M %p" } else { "%H:%M" }).to_string()
    }

    /// The same of what is to come, in a sentence: no zero before the hour, but for the 24 hours of an English clock.
    pub fn hour(&self, at: NaiveTime) -> String {
        let format = match (self.is_twelve(), self.french) {
            (true, _) => "%-I:%M %p",
            (false, true) => "%-H:%M",
            (false, false) => "%H:%M",
        };
        at.format(format).to_string()
    }

    const fn is_twelve(&self) -> bool {
        match self.hours {
            Hours::System => !self.french,
            Hours::Twelve => true,
            Hours::TwentyFour => false,
        }
    }

    /// Its two letters.
    pub(crate) const fn code(&self) -> &'static str {
        if self.french { "fr" } else { "en" }
    }

    pub(crate) fn either(&self, english: String, french: String) -> String {
        if self.french { french } else { english }
    }
}
