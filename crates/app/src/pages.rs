//! The settings: their pages by family in the place of the list, the search of them all, and each page as cards of
//! lines. Most lines are of a table; what is no setting has a file of its own.

pub mod accounts;
mod appearance;
pub mod archived;
pub mod browser;
mod buttons;
pub mod colours;
mod diagnostics;
mod extensions;
mod fonts;
mod found;
mod hooks;
pub mod keyboard;
pub mod limits;
mod lines;
pub mod machines;
pub mod mcp;
mod names;
pub mod others;
pub mod policy;
mod reach;
mod resources;
pub mod roster;
mod saved;
mod secrets;
pub mod sights;
mod stands;
mod system;
pub mod table;
mod tasks;
mod telemetry;
mod titles;
mod transcripts;
mod unlisted;
pub mod usage;
pub mod versions;
pub mod voice;
mod which;
pub mod worktrees;

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    form::{self, Written, named},
    sheet::{Look, icon_button, press},
    texts::{BROWSER, SETTINGS, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    updates,
};
use api::{Empty, accounts::QuotasParams, devices, installs, update};
use egui::{Frame, Id, Key, Margin, Rect, ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};
use found::PLACES;
use lines::CARDS;
pub use names::told;
use serde::{Deserialize, Serialize};

const TAB: f32 = 34.0;
const BACK: Text = Text("Back to conversations", "Retour aux conversations");
const SEARCH: Text = Text("Search settings", "Rechercher un réglage");
pub const OURS: Text = Text("This computer", "Cet ordinateur");
const NOTHING: Text = Text("No setting matches", "Aucun réglage ne correspond");

const ACCOUNTS: Text = Text(
    "An agent is the AI program that works in your conversations, such as Claude Code or Codex; each provider here brings one. An agent already signed in on this computer is picked up on its own.",
    "Un agent est le programme d'IA qui travaille dans vos conversations, comme Claude Code ou Codex\u{a0}; chaque fournisseur ici en apporte un. Un agent déjà connecté sur cet ordinateur est repris tout seul.",
);
const KEYBOARD: Text = Text(
    "Click a shortcut, then press the keys you want instead. It applies at once on this machine. Where it works limits a shortcut to a terminal or to outside one. In a terminal, the terminal's own shortcuts come before those set to Everywhere.",
    "Cliquez sur un raccourci, puis appuyez sur les touches voulues. Le changement s'applique aussitôt sur cette machine. Où il fonctionne réserve un raccourci au terminal ou au reste de l'app. Dans un terminal, les raccourcis du terminal passent avant ceux réglés sur Partout.",
);
const USAGE: Text = Text(
    "Spent through Boite. A turn is one message sent to an agent and its whole reply. Tokens include cache reads and writes. Costs are the tokens at each model's public API rates, from models.dev. A model with no listed rate uses the cost its agent reported. On a subscription this is not an invoice.",
    "Dépensé via Boite. Un tour, c'est un message envoyé à un agent et toute sa réponse. Les jetons comptent les lectures et les écritures de cache. Les coûts sont les jetons au tarif API public de chaque modèle, d'après models.dev. Un modèle sans tarif connu prend le coût rapporté par son agent. Sur un abonnement, ce n'est pas une facture.",
);
const MACHINES: Text = Text(
    "Each machine runs its own agents on its own files.",
    "Chaque machine exécute ses propres agents sur ses propres fichiers.",
);
const EXPERIMENTS: Text =
    Text("These are unfinished and can change or disappear.", "Ce n'est pas fini et peut changer ou disparaître.");
const VOICE: Text = Text(
    "Record up to two minutes. Boite turns your speech into text.",
    "Enregistrez deux minutes au maximum. Boite transforme votre voix en texte.",
);
const DIAGNOSTICS: Text = Text(
    "What this machine recorded about its own problems. An export or an issue is anonymized: paths, names and addresses become placeholders, conversation ids stay.",
    "Ce que cette machine a noté de ses propres problèmes. Un export ou un ticket est anonymisé\u{a0}: chemins, noms et adresses deviennent des marqueurs, les identifiants de conversation restent.",
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Page {
    Home,
    General,
    Archived,
    Appearance,
    Keyboard,
    Voice,
    Accounts,
    Limits,
    Usage,
    Mcp,
    Extensions,
    Brain,
    Browser,
    Machines,
    Advanced,
    Resources,
    Tasks,
    Experiments,
    Diagnostics,
}

/// The pages in the order they are listed, under the name of what they are about.
const FAMILIES: [(Option<Text>, &[Page]); 5] = [
    (None, &[Page::Home]),
    (Some(Text("App", "Application")), &[Page::General, Page::Archived, Page::Keyboard, Page::Voice, Page::Appearance]),
    (
        Some(Text("Agents", "Agents")),
        &[Page::Accounts, Page::Extensions, Page::Mcp, Page::Brain, Page::Limits, Page::Usage],
    ),
    (Some(Text("Connections", "Connexions")), &[Page::Browser, Page::Machines]),
    (
        Some(Text("Advanced", "Avancé")),
        &[Page::Advanced, Page::Resources, Page::Tasks, Page::Experiments, Page::Diagnostics],
    ),
];

impl Page {
    pub const fn name(self) -> Text {
        match self {
            Self::Home => Text("Home", "Accueil"),
            Self::General => Text("General", "Général"),
            Self::Archived => archived::TITLE,
            Self::Appearance => Text("Appearance", "Apparence"),
            Self::Keyboard => Text("Keyboard", "Clavier"),
            Self::Voice => Text("Voice", "Voix"),
            Self::Accounts => Text("Providers", "Fournisseurs"),
            Self::Limits => Text("Limits", "Limites"),
            Self::Usage => Text("Usage", "Consommation"),
            Self::Mcp => Text("MCP servers", "Serveurs MCP"),
            Self::Extensions => Text("Plugins", "Extensions"),
            Self::Brain => Text("Instructions and skills", "Instructions et compétences"),
            Self::Browser => BROWSER,
            Self::Machines => Text("Machines and updates", "Machines et mises à jour"),
            Self::Advanced => crate::texts::SYSTEM,
            Self::Resources => Text("Memory and processes", "Mémoire et processus"),
            Self::Tasks => tasks::TITLE,
            Self::Experiments => Text("Experiments", "Expérimentations"),
            Self::Diagnostics => Text("Diagnostics", "Diagnostic"),
        }
    }

    /// What the `i` of its title says.
    const fn about(self) -> Option<Text> {
        Some(match self {
            Self::Accounts => ACCOUNTS,
            Self::Archived => archived::INTRO,
            Self::Voice => VOICE,
            Self::Usage => USAGE,
            Self::Extensions => extensions::INTRO,
            Self::Keyboard => KEYBOARD,
            Self::Machines => MACHINES,
            Self::Tasks => tasks::INTRO,
            Self::Experiments => EXPERIMENTS,
            Self::Diagnostics => DIAGNOSTICS,
            Self::Home
            | Self::General
            | Self::Appearance
            | Self::Limits
            | Self::Mcp
            | Self::Brain
            | Self::Browser
            | Self::Advanced
            | Self::Resources => return None,
        })
    }

    const fn icon(self) -> char {
        match self {
            Self::Home => icon::HOUSE,
            Self::General => icon::SLIDERS,
            Self::Archived => icon::ARCHIVE,
            Self::Appearance => icon::PALETTE,
            Self::Keyboard => icon::KEYBOARD,
            Self::Voice => icon::MIC,
            Self::Accounts => icon::KEY,
            Self::Limits => icon::GAUGE,
            Self::Usage => icon::CHART,
            Self::Mcp => icon::PLUG,
            Self::Extensions => icon::PUZZLE,
            Self::Brain => icon::BRAIN,
            Self::Browser => icon::GLOBE,
            Self::Machines => icon::MONITOR,
            Self::Advanced => icon::WRENCH,
            Self::Resources => icon::CPU,
            Self::Tasks => icon::ACTIVITY,
            Self::Experiments => icon::FLASK,
            Self::Diagnostics => icon::STETHOSCOPE,
        }
    }

    /// What it shows that the window does not know yet.
    pub fn asks(self) -> Vec<Ask> {
        let machine = || Ask::learn::<api::resources::Machine>(Empty {});
        match self {
            // What was spent is asked for by its page, which knows of what period.
            Self::Home | Self::Appearance | Self::Usage | Self::Browser | Self::Experiments => Vec::new(),
            Self::General => {
                vec![Ask::learn::<api::telemetry::Get>(Empty {}), Ask::learn::<api::transcripts::Read>(Empty {})]
            }
            Self::Keyboard => vec![Ask::learn::<api::keybindings::Get>(Empty {})],
            Self::Archived => archived::asks(),
            Self::Voice => voice::asks(),
            Self::Accounts => {
                let held = Ask::learn::<api::secrets::Held>(Default::default());
                vec![Ask::learn::<installs::Updates>(api::Refresh { refresh: false }), held]
            }
            Self::Limits => {
                let quotas = Ask::learn::<api::accounts::Quotas>(QuotasParams { refresh: true, request_id: None });
                vec![quotas, Ask::learn::<api::gateway::Quotas>(api::Refresh { refresh: true })]
            }
            Self::Mcp => vec![Ask::learn::<api::mcp::List>(Empty {})],
            Self::Extensions => vec![Ask::learn::<api::plugins::List>(Empty {})],
            Self::Brain => vec![Ask::learn::<api::brain::Get>(Empty {}), Ask::learn::<api::hooks::Read>(Empty {})],
            Self::Machines => vec![
                Ask::learn::<api::group::Get>(Empty {}),
                Ask::learn::<devices::List>(Empty {}),
                Ask::learn::<devices::TailnetStatus>(Empty {}),
                Ask::learn::<devices::FirewallStatus>(Empty {}),
                Ask::learn::<api::policy::Get>(Empty {}),
                Ask::learn::<update::Get>(api::Refresh { refresh: true }),
            ],
            Self::Advanced => vec![
                machine(),
                Ask::learn::<devices::TailnetStatus>(Empty {}),
                Ask::learn::<devices::FirewallStatus>(Empty {}),
            ],
            Self::Resources => vec![
                machine(),
                Ask::learn::<api::resources::Memory>(Empty {}),
                Ask::learn::<api::resources::List>(Empty {}),
                Ask::learn::<api::trace::KeepAwake>(Empty {}),
            ],
            Self::Tasks => {
                vec![machine(), Ask::learn::<api::resources::Usage>(api::resources::UsageParams { watch: true })]
            }
            Self::Diagnostics => vec![Ask::learn::<api::logs::Summarize>(Default::default())],
        }
    }
}

/// What a person does in the pages.
#[derive(Default)]
pub struct Pages {
    written: Written,
    sought: String,
    servers: mcp::Servers,
    extensions: extensions::Extensions,
    machines: machines::Machines,
    pub voice: voice::Voice,
    /// Why a program was not added to those no agent sees.
    refused: Option<String>,
    /// The line that a link leads to, until it is in view.
    pub goal: Option<&'static str>,
}

impl Pages {
    /// The pages, in the place of the list, or the settings that have what is looked for.
    pub fn nav(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let middle = area.top() + 28.0;
        if icon_button(ui, set, pos2(area.left() + 16.0, middle), icon::ARROW_LEFT, 16.0, words.say(BACK), true) {
            orders.push(Order::Back);
        }
        let title = set.line(words.say(SETTINGS), Theme::text(Face::Title, 20.0, theme.foreground), 200.0);
        ui.painter().galley(pos2(area.left() + 38.0, middle - title.size().y / 2.0), title, theme.foreground);
        let field = Rect::from_min_size(area.min + vec2(0.0, 54.0), vec2(area.width(), TAB));
        self.search(ui, view, field);
        let list = area.with_min_y(field.bottom() + 10.0);
        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("pages"), |ui| {
            ui.set_clip_rect(list);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if self.sought.trim().is_empty() {
                    tabs(ui, view, orders);
                } else {
                    found::show(ui, view, &self.sought, orders);
                }
            });
        });
    }

    fn search(&mut self, ui: &mut Ui, view: &View, place: Rect) {
        let (set, theme) = (view.set, view.set.theme);
        ui.painter().rect(place, RADIUS_MD, theme.surface_2, Theme::hairline(theme.border), StrokeKind::Inside);
        let mark = set.icon(icon::SEARCH, 14.0, theme.muted);
        ui.painter().galley(place.left_center() + vec2(11.0, -mark.size().y / 2.0), mark, theme.muted);
        let hint = set.words.say(SEARCH);
        let edit = TextEdit::singleline(&mut self.sought)
            .id(Id::unique("search settings"))
            .font(Theme::text(Face::Text, 14.0, theme.foreground).font_id)
            .text_color(theme.foreground)
            .hint_text(egui::RichText::new(hint).color(theme.suggestion))
            .frame(Frame::NONE)
            .margin(Margin::symmetric(0, 8));
        let inside = place.with_min_x(place.left() + 32.0);
        let said =
            ui.put(inside, edit.desired_width(inside.width()).min_size(inside.size()).align(egui::Align2::LEFT_CENTER));
        let text = self.sought.clone();
        said.widget_info(|| named(hint, &text));
        if said.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.sought.clear();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, place: Rect, page: Page, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let mut goal = self.goal.take();
        form::page(ui, *view, (place, form::WIDE, ("settings", page)), (&mut self.written, orders), |form| {
            page.about().into_iter().for_each(|about| form.about(words.say(about)));
            which::title(form, page);
            policy::faults(form);
            form.goal = PLACES.iter().find(|(.., card)| goal == Some(card.0)).map(|(.., card)| words.say(*card));
            match page {
                Page::Mcp => self.servers.show(form),
                Page::Extensions => self.extensions.show(form),
                Page::Voice => self.voice.show(form),
                Page::Machines if self.machines.is_on_updates(form, goal.is_some()) => {
                    others::above(form, page);
                    return updates::each::show(form);
                }
                Page::Machines => machines::show(form, &mut self.machines),
                _ => others::above(form, page),
            }
            CARDS.iter().filter(|card| card.page == page).for_each(|card| card.show(form, &mut goal));
            others::below(form, page);
            if page == Page::Machines {
                sights::show(form, &mut self.refused);
            }
            // The card is where it stays once what is above it came.
            if page == Page::Machines && view.store.facts.of::<api::group::Get>().is_none() {
                self.goal = goal;
            }
        });
    }
}

fn tabs(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    for (family, pages) in FAMILIES {
        if let Some(family) = family {
            let head = set.line(set.words.say(family), Theme::text(Face::Title, TEXT_META, theme.subtle), 200.0);
            let room = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover()).0;
            ui.painter().galley(room.left_bottom() + vec2(10.0, -head.size().y - 4.0), head, theme.subtle);
        }
        for page in pages {
            let on = view.shown == Shown::Settings(*page);
            if tab(ui, view, page.icon(), (set.words.say(page.name()), None), on, page) {
                orders.push(Order::Setting(*page, None));
            }
        }
    }
}

/// A line of the list: its sign, its name and maybe where it is. Says whether it was chosen.
fn tab(
    ui: &mut Ui,
    view: &View,
    sign: char,
    (name, under): (&str, Option<&str>),
    on: bool,
    id: impl std::hash::Hash + std::fmt::Debug,
) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let tall = if under.is_some() { 48.0 } else { TAB };
    let place = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover()).0;
    if on {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    let pressed = press(ui, ui.scope_id().with(("tab", id)), place, name, Look::Bare, theme);
    if on {
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_selected(true));
    }
    let mark = set.icon(sign, 16.0, if on { theme.accent_text } else { theme.muted });
    ui.painter().galley(place.left_center() + vec2(10.0, -mark.size().y / 2.0), mark, theme.muted);
    let ink = if on { theme.foreground } else { theme.muted };
    let name = set.line(name, Theme::text(Face::Medium, form::TEXT_HEAD, ink), place.width() - 44.0);
    let under = under.map(|under| set.line(under, Theme::text(Face::Text, TEXT_META, theme.subtle), 200.0));
    let all = name.size().y + under.as_ref().map_or(0.0, |under| under.size().y);
    let at = place.left_center() + vec2(36.0, -all / 2.0);
    if let Some(under) = under {
        ui.painter().galley(at + vec2(0.0, name.size().y), under, theme.subtle);
    }
    ui.painter().galley(at, name, ink);
    pressed.clicked()
}
