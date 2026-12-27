//! Which of the optional buttons this window shows: a whole set at once, or one by one, by the place where they stand.

use crate::{
    app::Order,
    export::BRANCH,
    form::Form,
    habits::{Control, Profile},
    panel::Surface,
    sheet::Look,
    texts::{ADD_PROJECT, Text},
    theme::{Face, TEXT_META, Theme},
};
use egui::vec2;

const ALL: Text = Text("{} shown", "{} affichés");
const ESSENTIALS: Text = Text("Essentials", "L'essentiel");
const EVERY: Text = Text("Every button", "Tous les boutons");
const OWN: Text = Text("My picks", "Mes choix");
const ESSENTIALS_ABOUT: Text = Text(
    "The buttons most people use. The others wait in menus and the palette.",
    "Les boutons les plus utilisés. Les autres restent dans les menus et la palette.",
);
const EVERY_ABOUT: Text =
    Text("Every optional button, in every place below.", "Chaque bouton optionnel, à chaque endroit ci-dessous.");
const OWN_ABOUT: Text = Text(
    "Your own mix, switched below. Pick a set to start over.",
    "Votre propre sélection, réglée ci-dessous. Choisissez un ensemble pour repartir de zéro.",
);
const AGAIN: Text = Text("Replay the tour", "Revoir la prise en main");
const SIDE: Text = Text("Side panel menu", "Menu du panneau latéral");

/// Where the others stand, and what each is called.
const PLACES: [(Text, &[(Control, Text)]); 3] = [
    (
        Text("Conversation header", "En-tête de la conversation"),
        &[(Control::Branch, BRANCH), (Control::Terminal, Text("Terminal", "Terminal"))],
    ),
    (
        Text("Message bar", "Barre de saisie"),
        &[
            (Control::Context, Text("Context gauge", "Jauge de contexte")),
            (Control::Worktree, Text("Worktree", "Worktree")),
        ],
    ),
    (
        Text("Sidebar", "Barre latérale"),
        &[(Control::Limits, Text("Limits", "Limites")), (Control::AddProject, ADD_PROJECT)],
    ),
];

pub fn show(form: &mut Form, name: &str) {
    let (words, hidden) = (form.view.set.words, &form.view.store.hidden);
    let mut places: Vec<(Text, Vec<(Control, String)>)> = PLACES
        .iter()
        .map(|(place, own)| (*place, own.iter().map(|(one, name)| (*one, words.say(*name).to_string())).collect()))
        .collect();
    places.push((SIDE, Surface::controls(words, form.view.store).collect()));
    let now = Profile::of(hidden);
    let mut sets = vec![
        (Some(Profile::Everyday), words.say(ESSENTIALS).to_string()),
        (Some(Profile::Developer), words.say(EVERY).to_string()),
    ];
    // It is no set to pick: it says that the buttons below are neither.
    sets.extend(now.is_none().then(|| (None, words.say(OWN).to_string())));
    let about = match now {
        Some(Profile::Everyday) => ESSENTIALS_ABOUT,
        Some(Profile::Developer) => EVERY_ABOUT,
        None => OWN_ABOUT,
    };
    if let Some(Some(profile)) = form.pick(name, words.say(about), &sets, now) {
        form.orders.push(profile.hidden().set());
    }
    let every = places.iter().flat_map(|(_, own)| own);
    let (all, shown) =
        every.fold((0, 0), |(all, shown), (one, _)| (all + 1, shown + usize::from(form.view.store.shows(*one))));
    let count = words.either(format!("{shown} of {all}"), format!("{shown} sur {all}"));
    form.remark(&words.fill(ALL, count), form.view.set.theme.muted);
    for (place, own) in places {
        let theme = form.view.set.theme;
        let said = form.view.set.line(words.say(place), Theme::text(Face::Text, TEXT_META, theme.muted), form.wide());
        let line = form.more(said.size().y + 12.0);
        form.read(line.min + vec2(0.0, 6.0), said, theme.muted);
        let mut flipped = None;
        form.inset(|form| {
            for (one, name) in own {
                let on = form.view.store.shows(one);
                if form.pill(&name, on).clicked() {
                    flipped = Some(one);
                }
            }
        });
        if let Some(one) = flipped {
            form.orders.push(hidden.turned(one));
        }
    }
    form.more(8.0);
}

/// The way back to the tour.
pub fn tour(form: &mut Form, name: &str) {
    if form.button(name, "", form.view.set.words.say(AGAIN), Look::Outline) {
        form.orders.push(Order::Run("tour".into()));
    }
}
