//! What each step of the tour says, and what a person sets in it.

use super::{
    Welcome, detail, found, lead,
    scenes::{self, Scene},
    voice,
};
use crate::{
    app::Order,
    form::Form,
    habits::Profile,
    pages::table,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, Role, Sense, StrokeKind, WidgetInfo, vec2};

type Step = (Text, fn(&mut Welcome, &mut Form));

pub const STEPS: [Step; 6] = [
    (Text("Boite runs your agents", "Boite fait tourner vos agents"), welcome),
    (Text("First, which one are you?", "D'abord, qui êtes-vous\u{a0}?"), profile),
    (Text("A conversation that follows your work", "Une conversation qui suit votre travail"), agents),
    (Text("See what you have left", "Voir ce qu'il vous reste"), usage),
    (Text("Step away. Keep the conversation.", "Éloignez-vous. Gardez la conversation."), reach),
    (Text("Agents that do not interrupt you", "Des agents qui ne vous coupent pas"), quiet),
];

const TASKS: Text = Text(
    "One conversation per task. The agents keep working while you do something else.",
    "Une conversation par tâche. Les agents continuent pendant que vous faites autre chose.",
);
const SEARCHES: Text = Text(
    "{} finds any conversation, message or command, and Settings, Keyboard lists every shortcut.",
    "{} trouve n'importe quelle conversation, message ou commande, et Réglages, Clavier liste tous les raccourcis.",
);
const LATER: Text = Text(
    "Nothing is taken away either way. Appearance, in Settings, shows or hides any button, one by one.",
    "Rien n'est retiré, dans un cas comme dans l'autre. Apparence, dans les réglages, affiche ou masque chaque bouton, un par un.",
);
const LEFT: Text = Text(
    "See which subscription is filling up and when it resets, even with Boite in the background.",
    "Voyez quel abonnement se remplit et quand il se réinitialise, même avec Boite en arrière-plan.",
);
const MACHINES: Text = Text(
    "Drive a Boite running on a server or another computer from this app.",
    "Pilotez depuis cette application une Boite qui tourne sur un serveur ou un autre ordinateur.",
);
const DEMO: Text = Text("What it does", "Ce qu'elle fait");

/// Who a person says they are: what they say, what comes of it.
const PROFILES: [(Profile, char, Text, Text); 2] = [
    (
        Profile::Everyday,
        icon::COUNCIL,
        Text(
            "I'm not a developer! Don't confuse me with code and commands!",
            "Je ne suis pas dev\u{a0}! Ne m'embrouillez pas avec du code et des commandes\u{a0}!",
        ),
        Text(
            "A new conversation waits in Documents/Boite until you give it a folder, and the agent asks before it acts.",
            "Une nouvelle conversation attend dans Documents/Boite jusqu'à ce que vous lui donniez un dossier, et l'agent demande avant d'agir.",
        ),
    ),
    (
        Profile::Developer,
        icon::TERMINAL,
        Text("I'm a developer, give me the works.", "Je suis dev, mettez-moi la totale."),
        Text(
            "The app opens on your last project, conversations show the terminal and the process trace, and the panel opens on the changes.",
            "L'appli s'ouvre sur votre dernier projet, les conversations montrent le terminal et la trace des processus, le panneau s'ouvre sur les modifications.",
        ),
    ),
];

/// The parts of the step about a conversation: what each is called, what it says, and its picture.
const PARTS: [(Text, Text, Scene); 3] = [
    (
        Text("Change agent", "Changer d'agent"),
        Text(
            "Hand the task to another agent midway. It picks up the same conversation and its history.",
            "Passez la main à un autre agent en cours de route. Il reprend la même conversation et son historique.",
        ),
        Scene::Agents,
    ),
    (
        Text("Dictate", "Dicter"),
        Text(
            "Press the microphone and speak. You read the text before it is sent.",
            "Appuyez sur le micro et parlez. Vous relisez le texte avant qu'il parte.",
        ),
        Scene::Voice,
    ),
    (
        Text("Inspect changes", "Voir les modifications"),
        Text(
            "Changes, files, tasks and a browser, one key away.",
            "Modifications, fichiers, tâches et navigateur, à une touche.",
        ),
        Scene::Panel,
    ),
];

fn welcome(_: &mut Welcome, form: &mut Form) {
    let words = form.view.set.words;
    lead(form, words.say(TASKS));
    if let Some(keys) = form.view.store.chords.label("palette", words.french) {
        lead(form, &words.fill(SEARCHES, keys));
    }
    scenes::show(form, Scene::Tasks);
    form.bare(|form| table::one(form, "window.look.language", Some(icon::GLOBE)));
    form.bare(|form| table::one(form, "window.look.theme", Some(icon::PALETTE)));
}

fn profile(_: &mut Welcome, form: &mut Form) {
    let now = table::value(&form.view, "window.habits.profile");
    for (profile, mark, said, about) in PROFILES {
        let on = serde_json::to_value(profile).is_ok_and(|own| own == *now);
        if answer(form, (mark, form.view.set.words.say(said), form.view.set.words.say(about)), on) {
            form.orders.push(Order::Profile(profile));
        }
        form.ui.add_space(8.0);
    }
    detail(form, form.view.set.words.say(LATER));
}

/// A large answer, with what comes of it.
fn answer(form: &mut Form, (mark, said, about): (char, &str, &str), on: bool) -> bool {
    let (set, theme, wide) = (form.view.set, form.view.set.theme, form.ui.available_width());
    let title = set.text(said, Theme::text(Face::Title, TEXT_BODY, theme.foreground), wide - 86.0);
    let under = set.text(about, Theme::text(Face::Text, TEXT_META, theme.muted), wide - 86.0);
    let tall = title.size().y + under.size().y + 36.0;
    let place = form.ui.allocate_exact_size(vec2(wide, tall), Sense::hover()).0;
    let pressed = press(form.ui, Id::unique("profile").with(said), place, said, Look::Drawn, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{said} {about}")));
    let fill = if on || pressed.hovered() { theme.surface_3 } else { theme.surface_2 };
    let edge = if on { theme.muted } else { theme.edge };
    form.ui.painter().rect(place, RADIUS_LG, fill, Theme::hairline(edge), StrokeKind::Inside);
    let ink = if on { theme.foreground } else { theme.muted };
    let sign = set.icon(mark, 20.0, ink);
    form.ui.painter().galley(place.min + vec2(16.0, 17.0), sign, ink);
    let at = place.min + vec2(50.0, 16.0);
    form.ui.painter().galley(at, title.clone(), theme.foreground);
    form.ui.painter().galley(at + vec2(0.0, title.size().y + 4.0), under, theme.muted);
    if on {
        let check = set.icon(icon::CHECK, 13.0, theme.foreground);
        form.ui.painter().galley(place.right_top() + vec2(-26.0, 12.0), check, theme.foreground);
    }
    pressed.clicked()
}

fn agents(tour: &mut Welcome, form: &mut Form) {
    let words = form.view.set.words;
    // The longest of the three sets the height: what is under it does not move from one to the next.
    let top = form.ui.cursor().top();
    let tallest = PARTS.iter().map(|(_, says, _)| {
        let said = form.view.set.text(
            words.say(*says),
            Theme::text(Face::Text, TEXT_BODY, egui::Color32::WHITE),
            form.ui.available_width(),
        );
        said.size().y + 8.0
    });
    let under = top + tallest.fold(0.0, f32::max);
    let (_, says, scene) = PARTS[tour.part];
    lead(form, words.say(says));
    form.ui.add_space((under - form.ui.cursor().top()).max(0.0));
    scenes::show(form, scene);
    let parts: Vec<_> = PARTS.iter().enumerate().map(|(nth, (name, ..))| (nth, words.say(*name).to_string())).collect();
    if let Some(part) = form.tabs(words.say(DEMO), &parts, tour.part) {
        tour.part = part;
    }
    if scene == Scene::Voice {
        voice::show(tour, form);
    }
    found::show(form);
}

fn usage(_: &mut Welcome, form: &mut Form) {
    lead(form, form.view.set.words.say(LEFT));
    scenes::show(form, Scene::Usage);
}

fn reach(_: &mut Welcome, form: &mut Form) {
    let words = form.view.set.words;
    lead(form, words.say(scenes::REACH));
    scenes::show(form, Scene::Reach);
    detail(form, words.say(MACHINES));
}

fn quiet(_: &mut Welcome, form: &mut Form) {
    lead(form, form.view.set.words.say(scenes::QUIET));
    scenes::show(form, Scene::Quiet);
    // Both act on a Windows machine alone: elsewhere they say so, and stay put.
    let may = form.view.store.os == "windows";
    form.bare(|form| {
        form.part("quiet", may, |form| {
            table::one(form, "focusGuard", None);
            table::one(form, "muteAgents", None);
        });
    });
}

/// The place of the next line of this height.
pub fn row(form: &mut Form, tall: f32) -> Rect {
    form.ui.allocate_exact_size(vec2(form.ui.available_width(), tall), Sense::hover()).0
}
