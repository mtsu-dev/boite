//! What the settings and the pages beside the conversations say, in the two languages: a text used once stands where it
//! is used, those of several places are here.

use crate::words::Words;

/// The same text in English and in French.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text(pub &'static str, pub &'static str);

impl Words {
    pub const fn say(&self, text: Text) -> &'static str {
        if self.french { text.1 } else { text.0 }
    }

    /// The same with a name or a number in the place of its `{}`.
    pub fn fill(&self, text: Text, with: impl ToString) -> String {
        self.say(text).replace("{}", &with.to_string())
    }
}

pub const ACTIVITY: Text = Text("Activity", "Activité");
pub const SETTINGS: Text = Text("Settings", "Réglages");
pub const CONNECT: Text = Text("Connect a provider", "Connecter un fournisseur");
pub const LEFT: Text = Text("{}% left", "{}\u{a0}% restants");
pub const NONE: Text = Text("", "");
