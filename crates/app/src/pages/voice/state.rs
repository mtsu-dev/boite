//! The line that says whether a person can dictate now, and what gets them there when they cannot.

use super::{
    keys::{key, named},
    models::{self, megabytes},
};
use crate::{
    app::Order,
    form::{CONTROL, Form, LINE, button, button_wide},
    popover::meter,
    sheet::Look,
    texts::{CANCEL, COMES, MEGA, RETRY, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Empty,
    speech::{Config, Engine, Install, InstallCancel, InstallParams, KeyState, Service, Status},
};
use egui::{Color32, Rect, Role, Sense, WidgetInfo, pos2, vec2};

const READY_HERE: Text = Text("Ready, {} on this machine", "Prête, {} sur cette machine");
const READY_THERE: Text = Text("Ready, {} transcribes", "Prête, {} transcrit");
const UNCHECKED: Text = Text(
    "Key saved for {}: it is checked at the first dictation",
    "Clé enregistrée pour {}\u{a0}: elle sera vérifiée à la première dictée",
);
const UPDATE: Text = Text("Update engine", "Mettre à jour le moteur");
const UPDATE_ABOUT: Text = Text("A faster engine is available, 8 MB.", "Un moteur plus rapide est disponible, 8 Mo.");
const WITH_ENGINE: Text = Text("engine included", "moteur compris");
const FAILED: Text = Text("The download did not finish", "Le téléchargement ne s'est pas terminé");
const BROKEN: Text = Text("Voice settings could not be read", "Les réglages Voix sont illisibles");
const REPAIR: Text = Text("Save to repair", "Enregistrer pour réparer");
const REJECTED: Text = Text(
    "{} refused this key. Paste a working key, then save it.",
    "{} a refusé cette clé. Collez une clé valide, puis enregistrez-la.",
);
const NOT_SET_UP: Text = Text("Dictation is not set up", "La dictée n'est pas configurée");
const NEEDS_PROGRAM: Text = Text(
    "This machine also needs whisper-cli on PATH, or its path under Advanced.",
    "Cette machine a aussi besoin de whisper-cli dans le PATH, ou de son chemin sous Avancé.",
);
const SET_UP: Text = Text("Set up dictation", "Configurer la dictée");
const NEEDS_KEY: Text = Text("Add a {} key", "Ajoutez une clé {}");

/// What its button does.
enum Does {
    Ask(Order),
    /// Writes the settings again as they are.
    Mend,
}

struct State {
    text: String,
    under: String,
    /// The colour of the dot, or none when something is broken.
    dot: Option<Color32>,
    does: Option<(Text, Look, Does)>,
}

/// The line, and under it what went wrong with something else. Says whether the settings are to be written again.
pub fn show(form: &mut Form, config: &Config, status: &Status) -> bool {
    let set = form.view.set;
    let mends = line(form, State::of(set.words, set.theme, config, status), status);
    // A download that failed while another model is ready.
    if let Some(error) = &status.error
        && (status.ready || status.models.installing || status.engine == Engine::Api)
    {
        form.note(&set.words.kept(error), set.theme.danger);
    }
    mends
}

impl State {
    fn of(words: &Words, theme: &Theme, config: &Config, status: &Status) -> Self {
        let (models, service) = (&status.models, named(config.api_provider));
        let get = |name, look| {
            let params = InstallParams { model: None, url: None };
            Some((name, look, Does::Ask(Order::change::<Install>(params))))
        };
        let plain = |text: String| Self { text, under: String::new(), dot: Some(theme.faint), does: None };
        let bad = |text: String, under: &str| Self { under: under.into(), dot: None, ..plain(text) };
        match (&status.error, status.engine) {
            _ if models.installing => Self::downloading(words, theme, status),
            (_, Engine::Local) if status.ready => {
                let text = words.fill(READY_HERE, used(config, status));
                let old = models.runtime_outdated;
                let under = if old { words.say(UPDATE_ABOUT).into() } else { String::new() };
                let does = get(UPDATE, Look::Outline).filter(|_| old);
                Self { under, dot: Some(theme.success), does, ..plain(text) }
            }
            (_, Engine::Api) if status.ready => {
                let by = speaking(config, status);
                match key(status, by).1 {
                    KeyState::Unchecked => plain(words.fill(UNCHECKED, named(by))),
                    _ => Self { dot: Some(theme.success), ..plain(words.fill(READY_THERE, named(by))) },
                }
            }
            (Some(reason), Engine::Local) if status.local_ready => {
                let does = Some((REPAIR, Look::Primary, Does::Mend));
                Self { does, ..bad(words.say(BROKEN).into(), &words.kept(reason)) }
            }
            (Some(reason), Engine::Local) => {
                Self { does: get(RETRY, Look::Primary), ..bad(words.say(FAILED).into(), &words.kept(reason)) }
            }
            (None, Engine::Local) => {
                let model = models.models.iter().find(|model| model.id == config.model);
                let under = match model {
                    _ if !models.can_install_runtime => words.say(NEEDS_PROGRAM).into(),
                    Some(model) => format!("{}, {}", model.name, models::about(words, model)),
                    None => String::new(),
                };
                Self { under, does: get(SET_UP, Look::Primary), ..plain(words.say(NOT_SET_UP).into()) }
            }
            _ if key(status, config.api_provider).1 == KeyState::Rejected => bad(words.fill(REJECTED, service), ""),
            _ => plain(words.fill(NEEDS_KEY, service)),
        }
    }

    fn downloading(words: &Words, theme: &Theme, status: &Status) -> Self {
        let models = &status.models;
        let one = models.models.iter().find(|model| models.downloading.as_ref() == Some(&model.id));
        let whole = models.total_bytes;
        let far = megabytes(models.downloaded_bytes);
        let far = if whole > 0 { format!("{far} / {}", megabytes(whole)) } else { far.to_string() };
        let mut under = words.fill(MEGA, far);
        if one.is_some_and(|model| model.bytes > 0 && whole > model.bytes) {
            under = format!("{under}, {}", words.say(WITH_ENGINE));
        }
        Self {
            text: words.fill(COMES, one.map_or("", |model| &model.name)),
            under,
            dot: Some(theme.accent),
            does: Some((CANCEL, Look::Outline, Does::Ask(Order::change::<InstallCancel>(Empty {})))),
        }
    }
}

/// The name of what listens on this machine: a file that a person named goes before the list.
fn used<'a>(config: &'a Config, status: &'a Status) -> &'a str {
    if !config.model_path.is_empty() {
        return config.model_path.rsplit(['/', '\\']).next().unwrap_or_default();
    }
    let model = status.models.models.iter().find(|model| model.id == config.model);
    model.map_or(&config.model, |model| &model.name)
}

/// Who transcribes: the service that was chosen, or the other one when it alone has a key that works.
fn speaking(config: &Config, status: &Status) -> Service {
    let other = match config.api_provider {
        Service::Groq => Service::Openrouter,
        Service::Openrouter => Service::Groq,
    };
    let has = |of| matches!(key(status, of), (true, KeyState::Unchecked | KeyState::Working));
    if !has(config.api_provider) && config.fallback && has(other) { other } else { config.api_provider }
}

fn line(form: &mut Form, State { text, under, dot, does }: State, status: &Status) -> bool {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let brings = does.as_ref().is_some_and(|(name, ..)| *name == SET_UP);
    let sign = if brings { 20.0 } else { 0.0 };
    let end = does.as_ref().map_or(0.0, |(name, ..)| button_wide(set, words.say(*name)) + sign + 16.0);
    // Where the words would have no room beside the button, it is under them.
    let whole = form.ui.available_width() - 60.0;
    let is_under = end > 0.0 && whole - end < 180.0;
    let wide = if is_under { whole } else { whole - end };
    let text = set.text(text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide);
    let under = set.text(under, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let below = if under.text().is_empty() { 0.0 } else { under.size().y + 2.0 };
    let tall = text.size().y + below;
    let runs = status.models.installing;
    let rect = form.room((tall + 28.0).max(LINE) + if runs { 12.0 } else { 0.0 });
    let line = if runs { rect.with_max_y(rect.bottom() - 16.0) } else { rect };
    if runs {
        let (far, whole) = (status.models.downloaded_bytes as f64, status.models.total_bytes.max(1) as f64);
        let track = rect.with_min_y(rect.bottom() - 16.0).with_max_y(rect.bottom() - 12.0);
        meter(form.ui, theme, track, (far / whole) as f32, theme.accent, text.text());
    }

    let at = pos2(rect.left() + 20.0, line.center().y - tall / 2.0);
    let place = Rect::from_min_size(at, vec2(text.size().x.max(under.size().x), tall));
    let said = form.ui.interact(place, form.ui.scope_id().with("state"), Sense::hover());
    let all = [text.text(), under.text()].join(" ");
    said.widget_info(|| WidgetInfo::labeled(Role::Status, true, all.trim()));
    let mark = pos2(rect.left() + 4.0, line.center().y);
    if let Some(ink) = dot {
        form.ui.painter().circle_filled(mark, 4.0, ink);
    } else {
        let sign = set.icon(icon::WARNING, 16.0, theme.danger);
        form.ui.painter().galley(mark - sign.size() / 2.0, sign, theme.danger);
    }
    form.ui.painter().galley(at + vec2(0.0, text.size().y + 2.0), under, theme.muted);
    form.ui.painter().galley(at, text, theme.foreground);
    let Some((name, look, does)) = does else { return false };
    let place = if is_under {
        let place = form.more(CONTROL + 14.0);
        Rect::from_min_size(place.min + vec2(20.0, 0.0), vec2(end - 16.0, CONTROL))
    } else {
        line.with_min_x(line.right() - end + 16.0)
    };
    let pressed = if brings {
        let what = (Some(icon::DOWNLOAD), words.say(name));
        form.end(&mut place.right(), place.center().y, what, look).clicked()
    } else {
        button(form.ui, set, place, ("state", words.say(name)), look)
    };
    if !pressed {
        return false;
    }
    match does {
        Does::Mend => true,
        Does::Ask(order) => {
            form.orders.push(order);
            false
        }
    }
}
