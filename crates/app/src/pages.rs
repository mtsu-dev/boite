//! The settings: their pages by family in the place of the list, the search of them all, and each page as cards of
//! lines. Most lines are of a table; what is no setting has a file of its own.

mod accounts;
mod hooks;
mod lines;
mod machines;
pub mod mcp;
mod others;
mod table;

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    form::{self, Form, Written, named},
    limits,
    sheet::{Look, icon_button, press},
    texts::{SETTINGS, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::{Empty, accounts::QuotasParams, installs, resources, update};
use egui::{Frame, Id, Key, Margin, Rect, ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};
use lines::CARDS;

const TAB: f32 = 34.0;
const BACK: Text = Text("Back to conversations", "Retour aux conversations");
const SEARCH: Text = Text("Search settings", "Rechercher un réglage");
const OURS: Text = Text("This computer", "Cet ordinateur");
const NOTHING: Text = Text("No setting matches", "Aucun réglage ne correspond");
const HERE: Text = Text("Saved on this device", "Réglages enregistrés sur cet appareil");
const THERE: Text = Text("Agent settings apply on {}", "Les réglages des agents s'appliquent sur {}");

const ACCOUNTS: Text = Text(
    "An agent is the AI program that works in your conversations, such as Claude Code or Codex; each provider here brings one. An agent already signed in on this computer is picked up on its own.",
    "Un agent est le programme d'IA qui travaille dans vos conversations, comme Claude Code ou Codex\u{a0}; chaque fournisseur ici en apporte un. Un agent déjà connecté sur cet ordinateur est repris tout seul.",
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
const DIAGNOSTICS: Text = Text(
    "What this machine recorded about its own problems. An export or an issue is anonymized: paths, names and addresses become placeholders, conversation ids stay.",
    "Ce que cette machine a noté de ses propres problèmes. Un export ou un ticket est anonymisé\u{a0}: chemins, noms et adresses deviennent des marqueurs, les identifiants de conversation restent.",
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    General,
    Appearance,
    Keyboard,
    Accounts,
    Limits,
    Usage,
    Mcp,
    Brain,
    Machines,
    Advanced,
    Resources,
    Experiments,
    Diagnostics,
}

/// The pages in the order they are listed, under the name of what they are about.
const FAMILIES: [(Option<Text>, &[Page]); 5] = [
    (None, &[Page::Home]),
    (Some(Text("App", "Application")), &[Page::General, Page::Keyboard, Page::Appearance]),
    (Some(Text("Agents", "Agents")), &[Page::Accounts, Page::Mcp, Page::Brain, Page::Limits, Page::Usage]),
    (Some(Text("Connections", "Connexions")), &[Page::Machines]),
    (Some(Text("Advanced", "Avancé")), &[Page::Advanced, Page::Resources, Page::Experiments, Page::Diagnostics]),
];

impl Page {
    pub const fn name(self) -> Text {
        match self {
            Self::Home => Text("Home", "Accueil"),
            Self::General => Text("General", "Général"),
            Self::Appearance => Text("Appearance", "Apparence"),
            Self::Keyboard => Text("Keyboard", "Clavier"),
            Self::Accounts => Text("Providers", "Fournisseurs"),
            Self::Limits => Text("Limits", "Limites"),
            Self::Usage => Text("Usage", "Consommation"),
            Self::Mcp => Text("MCP servers", "Serveurs MCP"),
            Self::Brain => Text("Instructions and skills", "Instructions et compétences"),
            Self::Machines => Text("Machines and updates", "Machines et mises à jour"),
            Self::Advanced => Text("System", "Système"),
            Self::Resources => Text("Memory and processes", "Mémoire et processus"),
            Self::Experiments => Text("Experiments", "Expérimentations"),
            Self::Diagnostics => Text("Diagnostics", "Diagnostic"),
        }
    }

    /// What the `i` of its title says.
    const fn about(self) -> Option<Text> {
        Some(match self {
            Self::Accounts => ACCOUNTS,
            Self::Usage => USAGE,
            Self::Machines => MACHINES,
            Self::Experiments => EXPERIMENTS,
            Self::Diagnostics => DIAGNOSTICS,
            Self::Home
            | Self::General
            | Self::Appearance
            | Self::Keyboard
            | Self::Limits
            | Self::Mcp
            | Self::Brain
            | Self::Advanced
            | Self::Resources => return None,
        })
    }

    const fn icon(self) -> char {
        match self {
            Self::Home => icon::HOUSE,
            Self::General => icon::SLIDERS,
            Self::Appearance => icon::PALETTE,
            Self::Keyboard => icon::KEYBOARD,
            Self::Accounts => icon::KEY,
            Self::Limits => icon::GAUGE,
            Self::Usage => icon::CHART,
            Self::Mcp => icon::PLUG,
            Self::Brain => icon::BRAIN,
            Self::Machines => icon::MONITOR,
            Self::Advanced => icon::WRENCH,
            Self::Resources => icon::CPU,
            Self::Experiments => icon::FLASK,
            Self::Diagnostics => icon::STETHOSCOPE,
        }
    }

    /// What it shows that the window does not know yet.
    pub fn asks(self) -> Vec<Ask> {
        let machine = || Ask::learn::<resources::Machine>(Empty {});
        match self {
            Self::Home | Self::General | Self::Appearance | Self::Experiments => Vec::new(),
            Self::Keyboard => vec![Ask::learn::<api::keybindings::Get>(Empty {})],
            Self::Accounts => vec![Ask::learn::<installs::Updates>(api::Refresh { refresh: false })],
            Self::Limits => {
                vec![Ask::learn::<api::accounts::Quotas>(QuotasParams { refresh: true, request_id: None })]
            }
            Self::Usage => vec![Ask::learn::<api::usage::History>(others::month())],
            Self::Mcp => vec![Ask::learn::<api::mcp::List>(Empty {})],
            Self::Brain => vec![Ask::learn::<api::brain::Get>(Empty {}), Ask::learn::<api::hooks::Read>(Empty {})],
            Self::Machines => {
                vec![Ask::learn::<api::group::Get>(Empty {}), Ask::learn::<update::Get>(api::Refresh { refresh: true })]
            }
            Self::Advanced => vec![machine()],
            Self::Resources => vec![machine(), Ask::learn::<resources::List>(Empty {})],
            Self::Diagnostics => vec![Ask::learn::<api::logs::Logs>(Default::default())],
        }
    }
}

/// What a person does in the pages.
#[derive(Default)]
pub struct Pages {
    written: Written,
    sought: String,
    servers: mcp::Servers,
    machines: machines::Machines,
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
                    self.found(ui, view, orders);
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

    /// The settings whose words say what is looked for. Enter opens the first.
    fn found(&self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let sought = self.sought.trim().to_lowercase();
        let pages = FAMILIES.iter().flat_map(|(_, pages)| *pages);
        let pages = pages.map(|page| (*page, page.name(), None));
        let lines = CARDS.iter().flat_map(|card| card.lines.iter().map(|line| (card.page, line)));
        let named = pages.filter(|(_, name, _)| words.say(*name).to_lowercase().contains(&sought));
        let known = lines
            .filter(|(_, line)| line.is_there(view.store) && line.says(words, &sought))
            .map(|(page, line)| (page, line.name, Some(line.key)));
        let all: Vec<_> = named.chain(known).collect();
        if all.is_empty() {
            let text = Theme::text(Face::Text, TEXT_META, view.set.theme.muted);
            let said = view.set.line(words.say(NOTHING), text, ui.available_width());
            let room = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover()).0;
            ui.painter().galley(room.min + vec2(10.0, 10.0), said, view.set.theme.muted);
        }
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        for (nth, (page, name, key)) in all.into_iter().enumerate() {
            let under = key.map(|_| words.say(page.name()));
            if tab(ui, view, page.icon(), (words.say(name), under), false, (nth, key)) || (enter && nth == 0) {
                orders.push(Order::Setting(page, key));
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, place: Rect, page: Page, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let mut goal = self.goal.take();
        form::page(ui, *view, (place, form::WIDE, ("settings", page)), (&mut self.written, orders), |form| {
            let scope = match page {
                Page::Appearance => words.say(HERE).into(),
                _ => words.fill(THERE, &view.store.machine),
            };
            page.about().into_iter().for_each(|about| form.about(words.say(about)));
            form.title(words.say(page.name()), &scope);
            match page {
                Page::Mcp => self.servers.show(form),
                Page::Machines if self.machines.is_on_updates(form, goal.is_some()) => {
                    return others::above(form, page);
                }
                Page::Machines => machines::show(form, &mut self.machines),
                _ => others::above(form, page),
            }
            CARDS.iter().filter(|card| card.page == page).for_each(|card| card.show(form, &mut goal));
            others::below(form, page);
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

/// What is left of each subscription, all of it.
fn quotas(form: &mut Form) {
    let words = form.view.set.words;
    let shown = limits::shown(form.view.store);
    if shown.is_empty() {
        return form.card("", |form| form.note(words.say(limits::EMPTY), form.view.set.theme.muted));
    }
    for quota in shown {
        form.card(&quota.label, |form| limits::card(form, quota));
    }
}
