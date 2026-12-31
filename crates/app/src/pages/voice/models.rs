//! What listens on the machine of the core: the models that Boite brings, one from a link, and under them a program and
//! a file that a person names.

use crate::{
    app::Order,
    form::{CONTROL, Field, Form, LINE, TEXT_HEAD, button, button_wide},
    menu,
    sheet::{Look, press, spinner},
    texts::{ADD, DOWNLOAD, DOWNLOADING, MEGA, REMOVE, REMOVE_ONE, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::speech::{Backend, Config, Install, InstallParams, Model, Status, Tier, Uninstall, UninstallParams};
use egui::{Key, Rect, Role, Stroke, UiBuilder, WidgetInfo, pos2, vec2};

pub const ABOUT: Text = Text(
    "Cohere Nano makes the fewest mistakes and is as fast as Parakeet. Parakeet detects the language and knows more of the European ones. Nemotron writes the text while you speak. TinyASR is the smallest download of the four. Cohere Transcribe, Whistle and Whisper remain under Advanced for compatibility.",
    "Cohere Nano fait le moins d'erreurs et va aussi vite que Parakeet. Parakeet détecte la langue et connaît plus de langues européennes. Nemotron écrit le texte pendant que vous parlez. TinyASR est le plus petit téléchargement des quatre. Cohere Transcribe, Whistle et Whisper restent dans Avancé pour la compatibilité.",
);
const FAST: Text = Text("Small download", "Petit téléchargement");
const BALANCED: Text = Text("Fast and accurate", "Rapide et précis");
const ACCURATE: Text = Text("Most accurate", "Le plus précis");
const LIVE: Text = Text("Live text", "Texte en direct");
const STREAMING: Text = Text("Live transcription", "Transcription en direct");
const TINYASR: Text = Text(
    "English, Spanish, Italian, Portuguese, French and German, detected",
    "Anglais, espagnol, italien, portugais, français et allemand, détectés",
);
const WHISTLE: Text = Text(
    "English, French, German, Spanish, Italian, Dutch and Polish",
    "Anglais, français, allemand, espagnol, italien, néerlandais et polonais",
);
const PARAKEET: Text = Text("25 European languages, detected", "25 langues européennes, détectées");
const COHERE: Text = Text(
    "14 languages: the one set in Language above, else the app's",
    "14 langues\u{a0}: celle choisie dans Langue plus haut, sinon celle de l'app",
);
const FREES: Text = Text("This frees {}.", "Cela libère {}.");
const COMES_AGAIN: Text =
    Text("Using it again means downloading it again.", "Pour le réutiliser, il faudra le télécharger de nouveau.");
const LINK: Text = Text("Add from a link", "Ajouter depuis un lien");
const LINK_ABOUT: Text = Text(
    "An https link to a whisper.cpp ggml file, such as the ones on huggingface.co/ggerganov/whisper.cpp.",
    "Un lien https vers un fichier ggml de whisper.cpp, comme ceux de huggingface.co/ggerganov/whisper.cpp.",
);
const LINK_HINT: &str = "https://huggingface.co/.../ggml-model.bin";
const LINK_WRONG: Text = Text(
    "Enter an https link to a ggml Whisper model file, with no user name or password.",
    "Entrez un lien https vers un fichier de modèle Whisper ggml, sans nom d'utilisateur ni mot de passe.",
);
const ADVANCED: Text = Text("Advanced", "Avancé");
const PROGRAM: Text = Text("Whisper executable", "Exécutable Whisper");
const FILE: Text = Text("Model file", "Fichier du modèle");
const PATHS_ABOUT: Text = Text(
    "Leave both empty to use the models above. A model file set here wins over the list.",
    "Laissez les deux vides pour utiliser les modèles ci-dessus. Un fichier de modèle indiqué ici passe avant la liste.",
);

const WIDE: f32 = 380.0;

#[derive(Default)]
pub struct Models {
    /// The one that a person is about to remove.
    leaving: Option<String>,
    link: String,
    /// The core was asked for what the link leads to.
    sent: bool,
    wrong: bool,
}

pub const fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

/// How large a model is, what it is good at and what it understands.
pub fn about(words: &Words, model: &Model) -> String {
    let size = (model.bytes > 0).then(|| words.fill(MEGA, megabytes(model.bytes)));
    let good = model.tier.map(|tier| match tier {
        Tier::Fast => FAST,
        Tier::Balanced => BALANCED,
        Tier::Accurate => ACCURATE,
        Tier::Live => LIVE,
    });
    let knows = model.backend.and_then(|backend| match backend {
        Backend::Tinyasr => Some(TINYASR),
        Backend::Whistle => Some(WHISTLE),
        Backend::Parakeet => Some(PARAKEET),
        Backend::Cohere => Some(COHERE),
        Backend::Nemotron => None,
    });
    let live = (model.streaming == Some(true) && model.tier != Some(Tier::Live)).then_some(STREAMING);
    let say = |text: Option<Text>| text.map(|text| words.say(text).to_string());
    let parts = [size, say(good).or_else(|| model.host.clone()), say(knows), say(live)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// What a sign takes before the name of a button.
const SIGN: f32 = 20.0;

/// Whether the core would look at what is there: the rule is its own.
fn leads(link: &str) -> bool {
    let whole = link.len() <= 2048 && !link.contains(char::is_whitespace);
    let host = link.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next());
    whole && host.is_some_and(|host| !host.is_empty() && !host.contains('@'))
}

fn install(model: Option<String>, url: Option<String>) -> Order {
    Order::change::<Install>(InstallParams { model, url })
}

impl Models {
    pub fn show(&mut self, form: &mut Form, status: &Status, to: &mut Config) {
        let (words, models) = (form.view.set.words, &status.models);
        // One on its way is the one that will be in use, and a file that a person named goes before them all.
        let named = to.model_path.is_empty().then_some(&to.model);
        let on = models.downloading.as_ref().or(named).cloned();
        let is_on = |model: &Model| on.as_ref() == Some(&model.id);
        let (old, new): (Vec<_>, Vec<_>) = models.models.iter().partition(|model| model.legacy == Some(true));
        new.into_iter().for_each(|model| self.row(form, status, (model, is_on(model)), to));
        self.link(form, models.installing);

        let has = |model: &&Model| model.installed || model.id == to.model || is_on(model);
        let old: Vec<_> = old.into_iter().filter(has).collect();
        if old.iter().any(|model| is_on(model)) {
            form.begin_open(words.say(ADVANCED));
        }
        if !form.folds(words.say(ADVANCED), "") {
            return;
        }
        old.into_iter().for_each(|model| self.row(form, status, (model, is_on(model)), to));
        let hint = if models.can_install_runtime { "" } else { "whisper-cli" };
        form.about(words.say(PATHS_ABOUT));
        for (name, hint, path) in [(PROGRAM, hint, &mut to.executable), (FILE, "", &mut to.model_path)] {
            let look = Field { wide: WIDE, hint, ..Field::default() };
            if let Some(text) = form.field(words.say(name), "", path, look) {
                *path = text.trim().into();
            }
        }
    }

    /// A model: its line takes it, and brings it first when it is not there.
    fn row(&mut self, form: &mut Form, status: &Status, (model, on): (&Model, bool), to: &mut Config) {
        let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
        let comes = status.models.downloading.as_ref() == Some(&model.id);
        let leaves = model.installed && self.leaving.as_ref() == Some(&model.id);
        let does = words.say(if model.installed { REMOVE } else { DOWNLOAD });
        let wide = button_wide(set, does);
        // The one that brings it has a sign before its name.
        let end = if !model.installed {
            wide + SIGN
        } else if leaves {
            40.0 + wide
        } else {
            32.0
        };
        let under = if leaves {
            let size = words.fill(MEGA, megabytes(model.bytes));
            let frees = (model.bytes > 0).then(|| words.fill(FREES, size));
            [frees.as_deref().unwrap_or_default(), words.say(COMES_AGAIN)].join(" ").trim().to_string()
        } else {
            about(words, model)
        };
        let room = form.ui.available_width() - 40.0 - 28.0 - end - 24.0;
        let name = set.line(&*model.name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), room);
        let under = set.text(under, Theme::text(Face::Text, TEXT_META, theme.subtle), room);
        let tall = name.size().y + under.size().y + 2.0;
        let rect = form.room((tall + 24.0).max(LINE));

        let line = rect.with_max_x(rect.right() - end - 12.0).expand2(vec2(8.0, -4.0));
        let id = form.ui.scope_id().with(("model", &model.id));
        let pressed = press(form.ui, id, line, &model.name, Look::Bare, theme);
        pressed.widget_info(|| {
            let mut info = WidgetInfo::selected(Role::RadioButton, form.ui.is_enabled(), on, &model.name);
            info.current_text_value = Some(under.text().into());
            info
        });
        let mark = rect.left_center() + vec2(8.0, 0.0);
        let rim = Stroke::new(if on { 5.0 } else { 1.5 }, if on { theme.foreground } else { theme.switch_rim });
        form.ui.painter().circle_stroke(mark, if on { 5.5 } else { 7.25 }, rim);
        let at = pos2(rect.left() + 28.0, rect.center().y - tall / 2.0);
        form.ui.painter().galley(at + vec2(0.0, name.size().y + 2.0), under, theme.subtle);
        form.ui.painter().galley(at, name, theme.foreground);

        let place = Rect::from_min_max(pos2(rect.right() - end, rect.top()), rect.max);
        let busy = status.models.installing;
        let mut takes = pressed.clicked() && !comes;
        if comes {
            let text = set.line(words.say(DOWNLOADING), Theme::text(Face::Text, TEXT_META, theme.muted), wide + 40.0);
            let at = place.right_center() - vec2(text.size().x, text.size().y / 2.0);
            spinner(form.ui, pos2(at.x - 16.0, place.center().y), 6.0, theme.accent_text);
            form.ui.painter().galley(at, text, theme.muted);
        } else if model.installed {
            let bin = place.right_center() - vec2(16.0, 0.0);
            if menu::small(form.ui, set, id.with("leaves"), bin, icon::TRASH, &words.fill(REMOVE_ONE, &model.name))
                .clicked()
            {
                self.leaving = (!leaves).then(|| model.id.clone());
            }
            let place = place.with_max_x(place.left() + wide);
            if leaves && button(form.ui, set, place, (&model.id, does), Look::Outline) {
                self.leaving = None;
                form.orders.push(Order::change::<Uninstall>(UninstallParams { model: Some(model.id.clone()) }));
            }
        } else {
            form.part(("brings", &model.id), !busy, |form| {
                let mut right = place.right();
                takes |= form.end(&mut right, place.center().y, (Some(icon::DOWNLOAD), does), Look::Bare).clicked();
            });
        }
        if takes && model.installed {
            (to.model, to.model_path) = (model.id.clone(), String::new());
        } else if takes && !busy {
            form.orders.push(install(Some(model.id.clone()), None));
        }
    }

    /// The field that takes the address of another one.
    fn link(&mut self, form: &mut Form, busy: bool) {
        let (set, words) = (form.view.set, form.view.set.words);
        if self.sent && busy {
            (self.sent, self.link) = (false, String::new());
        }
        let (name, does) = (words.say(LINK), words.say(ADD));
        let wide = button_wide(set, does);
        form.about(words.say(LINK_ABOUT));
        let rect = form.line(name, "", WIDE + 8.0 + wide);
        let place = Rect::from_min_size(pos2(rect.left(), rect.center().y - CONTROL / 2.0), vec2(WIDE, CONTROL));
        let typed = form.write(place, name, &self.link, Field { hint: LINK_HINT, ..Field::default() });
        let enter = typed.is_some() && form.ui.input(|input| input.key_pressed(Key::Enter));
        self.link = typed.or(form.held(name).map(str::to_string)).unwrap_or(std::mem::take(&mut self.link));
        self.wrong &= form.held(name).is_none();
        let ready = !busy && !self.link.trim().is_empty();
        let end = rect.with_min_x(place.right() + 8.0);
        if may(form, end, ready, (name, does), Look::Outline) || (enter && ready) {
            let link = self.link.trim();
            self.wrong = !leads(link);
            if !self.wrong {
                self.sent = true;
                form.orders.push(install(None, Some(link.into())));
            }
        }
        if self.wrong {
            form.note(words.say(LINK_WRONG), set.theme.danger);
        }
    }
}

/// A button that a person may press now, or only read.
fn may(form: &mut Form, place: Rect, may: bool, what: (&str, &str), look: Look) -> bool {
    let mut ui = form.ui.new_child(UiBuilder::new().max_rect(place).id_salt(what));
    if !may {
        ui.disable();
    }
    button(&ui, form.view.set, place, what, look)
}

#[cfg(test)]
mod tests {
    use super::leads;

    #[test]
    fn a_link_is_one_that_the_core_would_follow() {
        assert!(leads("https://models.test/a/ggml-tiny.bin?download=true"));
        for wrong in ["", "http://models.test/a.bin", "https://", "https://me:key@models.test/a.bin", "https://a b"] {
            assert!(!leads(wrong), "{wrong}");
        }
    }
}
