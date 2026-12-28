//! The windows of other programs: those the agents of a project may see, and those no agent ever sees.

use super::Page;
use crate::{
    app::Order,
    ask::Ask,
    form::{CONTROL, Field, Form, button, button_wide, hand, keep, sure_button, sure_wide},
    sheet::{Look, icon_button},
    store::News,
    texts::{ADD, REFRESH, TAKE_OUT, Text},
    theme::icon,
};
use api::{
    ProjectId,
    projects::{Project, ProjectParams},
    settings,
    windows::{Allowed, AllowedApp, Allowlist, EXCLUDED, Revoke, RevokeParams},
};
use egui::{Id, Rect, vec2};
use serde_json::Value;
use std::sync::LazyLock;

pub const SEEN: Text = Text("Windows that agents may see", "Fenêtres visibles par les agents");
const ABOUT_SEEN: Text = Text(
    "Apps whose windows agents of a project may capture without asking. A project adds one when you answer Always for this project on a capture request.",
    "Les agents d'un projet peuvent capturer les fenêtres de ces applications sans demander votre accord. Une application est ajoutée quand vous choisissez Toujours pour ce projet dans une demande de capture.",
);
const NO_ONE: Text = Text(
    "No app is allowed yet. Apps get added from a capture request in the conversation.",
    "Aucune application n'est encore autorisée. Les applications sont ajoutées depuis une demande de capture dans la conversation.",
);
pub const NEVER: Text = Text("Windows that agents never see", "Fenêtres jamais montrées aux agents");
pub const NAMED: Text = Text("Executable name or path", "Nom ou chemin de l'exécutable");
const ABOUT_NEVER: Text = Text(
    "Executable names or paths no agent may capture, even with your permission.",
    "Aucun agent ne peut capturer les fenêtres de ces exécutables, même avec votre accord. Indiquez leur nom ou leur chemin.",
);
static ALWAYS: LazyLock<[String; 2]> = LazyLock::new(|| {
    [
        "Password managers and the sign-in screen are always excluded: {}.",
        "Les gestionnaires de mots de passe et l'écran de connexion sont toujours exclus : {}.",
    ]
    .map(|text| text.replace("{}", &EXCLUDED.join(", ")))
});
const NONE: Text = Text("No app added.", "Aucune application ajoutée.");
const STOPS: Text = Text("Stop excluding {}", "Ne plus exclure {}");
const LISTED: Text = Text("{} is already on the list.", "{} est déjà dans la liste.");
const LONG: Text =
    Text("A name or path holds {} characters at most.", "Un nom ou un chemin compte {} caractères au plus.");
const HINT: Text = if cfg!(windows) {
    Text("game.exe or C:\\Games\\game.exe", "game.exe ou C:\\Games\\game.exe")
} else if cfg!(target_os = "macos") {
    Text("Game or /Applications/Game.app", "Game ou /Applications/Game.app")
} else {
    Text("game or /usr/bin/game", "game ou /usr/bin/game")
};
const KEY: &str = "windowCaptureExclusions";
/// What the core takes in one name.
const MOST: usize = 300;

/// What each project lets its agents see, which the core says one project at a time.
pub fn asks(projects: &[Project]) -> Vec<Ask> {
    let projects = projects.iter().filter(|project| project.kind.is_none());
    projects.map(|project| Ask::of::<Allowlist>(ProjectParams { project_id: project.id }, heard(project.id))).collect()
}

fn heard(project: ProjectId) -> impl Fn(Result<Allowed, api::Problem>) -> News + Clone + Send + Sync + 'static {
    move |answer| News::Allowed(project, answer.map_err(|problem| problem.message))
}

pub fn show(form: &mut Form, refused: &mut Option<String>) {
    let words = form.view.set.words;
    form.about(words.say(ABOUT_SEEN));
    // Another device may allow one meanwhile, which the core tells nobody.
    form.again(words.say(REFRESH), Order::Setting(Page::Machines, None));
    form.card(words.say(SEEN), seen);
    form.about(words.say(ABOUT_NEVER));
    form.about(words.say(Text(&ALWAYS[0], &ALWAYS[1])));
    form.card(words.say(NEVER), |form| never(form, refused));
}

fn seen(form: &mut Form) {
    let (store, set) = (form.view.store, form.view.set);
    let lists = || store.projects.iter().filter_map(|project| Some((project, store.allowed.get(&project.id)?)));
    if lists().next().is_none() && store.projects.iter().any(|project| project.kind.is_none()) {
        return form.wait();
    }
    if lists().all(|(_, list)| list.as_ref().is_ok_and(|list| list.apps.is_empty())) {
        return form.note(set.words.say(NO_ONE), set.theme.muted);
    }
    for (project, list) in lists() {
        let apps = match list {
            Err(problem) => {
                form.note(&format!("{}: {problem}", project.name), set.theme.danger);
                continue;
            }
            Ok(list) => &list.apps,
        };
        if !apps.is_empty() {
            form.note(&project.name, set.theme.muted);
        }
        // Two projects may let the same program be seen.
        form.part(project.id, true, |form| apps.iter().for_each(|app| allowed(form, project.id, app)));
    }
}

fn allowed(form: &mut Form, project_id: ProjectId, app: &AllowedApp) {
    let set = form.view.set;
    let remove = (&*app.path, set.words.say(TAKE_OUT));
    let place = form.told(&app.process, "", &app.path, sure_wide(form.ui, set, remove));
    if sure_button(form.ui, set, place, remove) {
        let params = RevokeParams { project_id, path: app.path.clone() };
        let then = heard(project_id);
        form.orders.push(Order::Ask(Ask::of::<Revoke>(params, move |answer| match answer {
            Ok(left) => then(Ok(left)),
            Err(problem) => News::Refused(problem.message),
        })));
    }
}

fn never(form: &mut Form, refused: &mut Option<String>) {
    let (words, theme, store) = (form.view.set.words, form.view.set.theme, form.view.store);
    // The whole list is sent each time: nothing is changed in one that is not known yet.
    let Some(all) = store.settings.get(KEY) else { return form.wait() };
    let known = all.as_array().into_iter().flatten().filter_map(Value::as_str);
    // What was sent last, until the core says it back: the next change goes on from it.
    let id = Id::unique("the programs that were sent");
    let mut sent = hand::<Option<Vec<String>>>(form.ui.ctx(), store, id);
    match store.facts.of::<settings::Set>().filter(|_| sent.is_some()) {
        Some(Err(reason)) => (sent, *refused) = (None, Some(reason.into())),
        Some(Ok(all)) if sent.iter().flatten().eq(all.window_capture_exclusions.0.iter().map(|one| &one.0)) => {
            sent = None
        }
        _ => {}
    }
    let names = sent.clone().unwrap_or_else(|| known.map(Into::into).collect());
    if names.is_empty() {
        form.note(words.say(NONE), theme.muted);
    }
    if let Some(wanted) = change(form, &names, refused) {
        form.orders.extend(Order::sets(KEY, wanted.clone().into()));
        sent = Some(wanted);
    }
    refused.iter().for_each(|refused| form.note(refused, theme.danger));
    keep(form.ui.ctx(), store, id, sent);
}

/// The names, and the field for one more. Gives those the person wants from now on.
fn change(form: &mut Form, names: &[String], refused: &mut Option<String>) -> Option<Vec<String>> {
    let words = form.view.set.words;
    let mut stays = names.to_vec();
    for name in names {
        let place = form.told(name, "", "", CONTROL);
        if icon_button(form.ui, form.view.set, place.center(), icon::CLOSE, 15.0, &words.fill(STOPS, name), true) {
            stays.retain(|other| other != name);
            *refused = None;
        }
    }
    if let Some(name) = one_more(form) {
        let name = name.trim();
        let listed = stays.iter().find(|other| other.to_lowercase() == name.to_lowercase());
        *refused = match listed {
            Some(listed) => Some(words.fill(LISTED, listed)),
            None if name.chars().count() > MOST => Some(words.fill(LONG, MOST)),
            None => None,
        };
        if refused.is_none() && !name.is_empty() {
            stays.push(name.into());
        }
    }
    (stays != names).then_some(stays)
}

/// The field for one more, as wide as the card, and the button that takes what is in it. To leave the field does too.
fn one_more(form: &mut Form) -> Option<String> {
    let (words, set) = (form.view.set.words, form.view.set);
    let (name, does) = (words.say(NAMED), words.say(ADD));
    let rect = form.room(CONTROL + 24.0);
    let wide = button_wide(set, does);
    let place = Rect::from_center_size(rect.center(), vec2(rect.width(), CONTROL));
    let field = place.with_max_x(place.right() - wide - 8.0);
    let written = form.write(field, name, "", Field { hint: words.say(HINT), ..Field::default() });
    let held = form.held(name).unwrap_or_default().to_string();
    let mut takes = false;
    form.part("add", !held.trim().is_empty(), |form| {
        takes = button(form.ui, set, place.with_min_x(place.right() - wide), (name, does), Look::Outline);
    });
    if takes {
        form.forget(name);
        return Some(held);
    }
    written
}
