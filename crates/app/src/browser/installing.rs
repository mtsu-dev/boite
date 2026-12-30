//! The card of the settings that puts this page among the applications of the device. An installed one has none.

use crate::{
    form::Form,
    sheet::Look,
    texts::{INSTALL, Text},
};
use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen]
extern "C" {
    /// `is` once it is installed, `asks` where the browser lets the page ask for it, or nothing.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn installed() -> String;
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn install();
}

const TITLE: Text = Text("Install Boite", "Installer Boite");
const ABOUT: Text =
    Text("Opens in its own window, from its own icon", "S'ouvre dans sa propre fenêtre, depuis son icône");
const HOW: Text = Text(
    "On iPhone, open Share in Safari, then Add to Home Screen. On Android, use Install app or Add to Home screen in the browser menu.",
    "Sur iPhone, ouvrez Partager dans Safari, puis Sur l'écran d'accueil. Sur Android, utilisez Installer l'application ou Ajouter à l'écran d'accueil dans le menu du navigateur.",
);

pub fn card(form: &mut Form) {
    let state = installed();
    if state == "is" {
        return;
    }
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.card(words.say(TITLE), |form| {
        if state != "asks" {
            form.note(words.say(HOW), theme.muted);
        } else if form.button(words.say(TITLE), words.say(ABOUT), words.say(INSTALL), Look::Outline) {
            install();
        }
    });
}
