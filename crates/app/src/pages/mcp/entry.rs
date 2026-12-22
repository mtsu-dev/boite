//! A variable or a header of a server: its line in the form, and what the core is told of them all.

use crate::{
    form::{CONTROL, Field, Form, switch},
    sheet::icon_button,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::mcp::{Patch, Values};
use egui::{Rect, pos2, vec2};
use std::collections::BTreeSet;

const KEY: Text = Text("Key", "Clé");
const VALUE: Text = Text("Value", "Valeur");
const SECRET: Text = Text("Secret", "Secret");
const SAVED: Text = Text("Leave blank to keep the saved value.", "Laissez vide pour conserver la valeur.");
const TAKE_OUT: Text = Text("Remove {}", "Retirer {}");
const TWICE: Text = Text("Use each key only once.", "Utilisez chaque clé une seule fois.");
const RENAMED: Text = Text(
    "Enter a new value to rename a saved secret.",
    "Saisissez une nouvelle valeur pour renommer un secret enregistré.",
);

/// No answer of the core has the value of a secret, so a saved one shows none.
#[derive(Default)]
pub struct Entry {
    pub key: String,
    pub value: String,
    pub secret: bool,
    pub saved: Option<String>,
    /// What goes in front of a key that was pasted without it.
    pub prefix: Option<String>,
}

impl Entry {
    /// Its value, with what goes in front of the key of a header that has none.
    fn whole(&self) -> String {
        let value = self.value.trim();
        if value.is_empty() || value.contains(' ') || !self.key.trim().eq_ignore_ascii_case("authorization") {
            return self.value.clone();
        }
        format!("{}{value}", self.prefix.as_deref().unwrap_or("Bearer "))
    }

    pub fn shown(key: &str) -> Self {
        Self { key: key.into(), ..Self::default() }
    }

    /// Its key, its value and whether that is a secret, on one line. Says whether it is to go.
    pub fn show(&mut self, form: &mut Form, nth: usize) -> bool {
        let (set, words) = (form.view.set, form.view.set.words);
        let rect = form.room(CONTROL + 20.0);
        let at = |left, wide| Rect::from_min_size(pos2(left, rect.center().y - CONTROL / 2.0), vec2(wide, CONTROL));
        let nth = nth + 1;
        let name = format!("{} {nth}", words.say(KEY));
        let look = Field { hint: words.say(KEY), ..Field::default() };
        let written = form.write(at(rect.left(), 220.0), &name, &self.key, look);
        keep(form, &name, written, &mut self.key);
        let name = format!("{} {nth}", words.say(VALUE));
        let hint = if self.saved.is_some() && self.secret { SAVED } else { VALUE };
        let look = Field { hint: words.say(hint), secret: self.secret, ..Field::default() };
        let written = form.write(at(rect.left() + 228.0, rect.width() - 228.0 - 160.0), &name, &self.value, look);
        keep(form, &name, written, &mut self.value);
        let secret = set.line(words.say(SECRET), Theme::text(Face::Text, TEXT_META, set.theme.muted), 60.0);
        let middle = rect.center().y;
        let place = pos2(rect.right() - 146.0, middle - secret.size().y / 2.0);
        form.ui.painter().galley(place, secret, set.theme.muted);
        let name = format!("{} {nth}", words.say(SECRET));
        if switch(form.ui, set, pos2(rect.right() - 66.0, middle), &name, self.secret) {
            self.secret = !self.secret;
        }
        let name = words.fill(TAKE_OUT, if self.key.is_empty() { words.say(KEY) } else { &self.key });
        icon_button(form.ui, set, pos2(rect.right() - 14.0, middle), icon::CLOSE, 14.0, &name, true)
    }
}

/// A field that is one of several of a form: what is typed in it counts at once.
pub fn typed(form: &mut Form, name: &str, about: &str, text: &mut String, look: Field) {
    let written = form.field(name, about, text, look);
    keep(form, name, written, text);
}

fn keep(form: &Form, name: &str, written: Option<String>, text: &mut String) {
    if let Some(now) = written.or_else(|| form.held(name).map(Into::into)) {
        *text = now;
    }
}

/// What shows, and the secrets that change: one whose key is gone is taken away.
pub fn values(entries: &[Entry], saved: &[String], is_exact: bool) -> Result<(Values, Patch), Text> {
    let same = |key: &str| if is_exact { key.to_string() } else { key.to_lowercase() };
    let (mut shown, mut secret, mut keys, mut kept) = (Values::new(), Patch::new(), BTreeSet::new(), BTreeSet::new());
    for entry in entries {
        let key = entry.key.trim();
        if key.is_empty() && entry.value.is_empty() {
            continue;
        }
        if !keys.insert(same(key)) {
            return Err(TWICE);
        }
        let value = entry.whole();
        if !entry.secret {
            shown.insert(key.into(), value);
        } else if !value.is_empty() {
            secret.insert(key.into(), Some(value));
            kept.insert(same(key));
        } else if let Some(before) = &entry.saved {
            if same(before) != same(key) {
                return Err(RENAMED);
            }
            kept.insert(same(key));
        }
    }
    for key in saved.iter().filter(|key| !kept.contains(&same(key))) {
        secret.insert(key.clone(), None);
    }
    Ok((shown, secret))
}
