//! The settings: their pages by family in the place of the list, the search of them all, and each page as cards of
//! lines. Most lines are of a table; what is no setting has a file of its own.

pub mod accounts;
pub mod appearance;
pub mod archived;
mod brain;
pub mod browser;
mod buttons;
pub mod changes;
pub mod colours;
mod compaction;
mod dexter;
mod diagnostics;
mod extensions;
mod fonts;
pub mod found;
mod halves;
mod home;
mod hooks;
mod index;
mod instructions;
pub mod keyboard;
pub mod limits;
mod lines;
pub mod machines;
pub mod mcp;
pub mod names;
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
pub mod which;
pub mod worktrees;

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    form::{self, Written, named},
    phone,
    sheet::{Look, press},
    texts::{BROWSER, SETTINGS, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    updates,
};
use api::{Empty, devices, installs, plugins::InspectParams, update};
use egui::{Context, Frame, Id, Key, Margin, Rect, ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};
use found::PLACES;
use lines::CARDS;
pub use names::told;
use serde::{Deserialize, Serialize};
use std::mem;

const TAB: f32 = 34.0;
/// Between two of them.
const APART: f32 = 1.0;
const FIELD: f32 = 30.0;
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
    /// This one and the next two are pages of a phone alone: a desktop has their cards in the general one.
    Conversations,
    Notices,
    Worktrees,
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
            Self::Conversations => Text("Conversations", "Conversations"),
            Self::Notices => Text("Notifications", "Notifications"),
            Self::Worktrees => Text("Worktrees", "Worktrees"),
            Self::Archived => archived::TITLE,
            Self::Appearance => Text("Appearance", "Apparence"),
            Self::Keyboard => Text("Keyboard", "Clavier"),
            Self::Voice => Text("Voice", "Voix"),
            Self::Accounts => Text("Providers", "Fournisseurs"),
            Self::Limits => Text("Limits", "Limites"),
            Self::Usage => Text("Usage", "Consommation"),
            Self::Mcp => Text("MCP Servers", "Serveurs MCP"),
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
            | Self::Conversations
            | Self::Notices
            | Self::Worktrees
            | Self::Appearance
            | Self::Limits
            | Self::Mcp
            | Self::Brain
            | Self::Browser
            | Self::Advanced
            | Self::Resources => return None,
        })
    }

    /// Where its cards are, on a phone or not.
    pub const fn at(self, is_phone: bool) -> Self {
        match self {
            Self::Conversations | Self::Notices | Self::Worktrees if !is_phone => Self::General,
            page => page,
        }
    }

    /// The page of a phone that leads to it, when that is not the list of them all.
    pub const fn over(self) -> Option<Self> {
        match self {
            Self::Conversations | Self::Notices | Self::Worktrees | Self::Archived => Some(Self::General),
            _ => None,
        }
    }

    const fn icon(self) -> char {
        match self {
            Self::Home => icon::HOUSE,
            Self::General => icon::SLIDERS,
            Self::Conversations => icon::MESSAGES,
            Self::Notices => icon::PHONE,
            Self::Worktrees => icon::BRANCH,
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

    /// Whether this window has it: some belong to the one that a machine is of.
    pub fn is_there(self, view: &View) -> bool {
        let is_owned = matches!(
            self,
            Self::Worktrees
                | Self::Keyboard
                | Self::Accounts
                | Self::Extensions
                | Self::Mcp
                | Self::Brain
                | Self::Browser
                | Self::Resources
                | Self::Diagnostics
        );
        !(is_owned && view.store.guest)
    }

    /// What it shows that the window does not know yet.
    pub fn asks(self) -> Vec<Ask> {
        let machine = || Ask::learn::<api::resources::Machine>(Empty {});
        match self {
            // What was spent is asked for by its page, which knows of what period.
            Self::Home => vec![Ask::learn::<devices::List>(Empty {}), Ask::learn::<api::speech::Read>(Empty {})],
            Self::Appearance | Self::Usage | Self::Browser | Self::Conversations | Self::Worktrees => Vec::new(),
            Self::Experiments => vec![Ask::learn::<api::desktop::PointerKey>(Default::default())],
            Self::General => vec![
                Ask::learn::<api::telemetry::Get>(Empty {}),
                Ask::learn::<api::transcripts::Read>(Empty {}),
                #[cfg(target_arch = "wasm32")]
                Ask::learn::<api::push::Status>(Empty {}),
            ],
            Self::Notices => vec![
                #[cfg(target_arch = "wasm32")]
                Ask::learn::<api::push::Status>(Empty {}),
            ],
            Self::Keyboard => vec![Ask::learn::<api::keybindings::Get>(Empty {})],
            Self::Archived => archived::asks(),
            Self::Voice => voice::asks(),
            Self::Accounts => {
                let held = Ask::learn::<api::secrets::Held>(Default::default());
                // The gateway of the subscriptions may be a plugin.
                let plugins = Ask::learn::<api::plugins::List>(Empty {});
                vec![Ask::learn::<installs::Updates>(api::Refresh { refresh: false }), held, plugins]
            }
            // What is left of each account is read by itself wherever it shows.
            Self::Limits => vec![
                Ask::learn::<api::gateway::Quotas>(api::Refresh { refresh: false }),
                Ask::learn::<api::plugins::List>(Empty {}),
            ],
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

/// Says that a page asks something, which Escape answers with no.
pub fn asks(ctx: &Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(Id::unique("a page asks"), now));
}

/// Whether what was drawn last asked something: the keys are read before anything is drawn.
pub fn is_asked(ctx: &Context) -> bool {
    let asked = ctx.data(|data| data.get_temp::<u64>(Id::unique("a page asks")));
    asked.is_some_and(|asked| ctx.cumulative_pass_nr() <= asked + 1)
}

/// Where a setting is looked for.
fn field() -> Id {
    Id::unique("search settings")
}

/// What a person does in the pages.
#[derive(Default)]
pub struct Pages {
    written: Written,
    sought: String,
    /// Which of those that were found Enter opens.
    at: usize,
    /// The keys of this frame are for the search.
    hears: bool,
    /// When its pages were last drawn.
    seen: u64,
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
        if phone::is_on(ui.ctx()) {
            return self.index(ui, view, area, orders);
        }
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let middle = area.top() + 28.0;
        // The whole head leads back, its words too.
        let head = Rect::from_center_size(pos2(area.center().x, middle), vec2(area.width(), 40.0));
        if press(ui, ui.scope_id().with("back"), head, words.say(BACK), Look::Bare, theme).clicked() {
            orders.push(Order::Leave);
        }
        let mark = set.icon(icon::CHEVRON_LEFT, 16.0, theme.subtle);
        ui.painter().galley(pos2(area.left() + 7.0, middle - mark.size().y / 2.0), mark, theme.subtle);
        let title = set.line(words.say(SETTINGS), Theme::text(Face::Title, 20.0, theme.foreground), 200.0);
        ui.painter().galley(pos2(area.left() + 27.0, middle - title.size().y / 2.0), title, theme.foreground);
        let field = Rect::from_min_size(area.min + vec2(0.0, 56.0), vec2(area.width(), FIELD));
        self.search(ui, view, field, orders);
        let list = area.with_min_y(field.bottom() + 8.0);
        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("pages"), |ui| {
            ui.set_clip_rect(list);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                tabs(ui, view, !self.is_seeking(), orders);
            });
        });
    }

    fn is_seeking(&self) -> bool {
        !self.sought.trim().is_empty()
    }

    /// Another page shows: what was looked for is found.
    pub fn found(&mut self, goal: Option<&'static str>) {
        (self.goal, self.at) = (goal, 0);
        self.sought.clear();
    }

    /// The page of the extensions is to show this one.
    pub fn previews(&mut self, wanted: InspectParams) {
        self.extensions.wanted = Some(wanted);
    }

    /// The settings open to be looked through: the keyboard is in the field then.
    pub fn open(&mut self, ctx: &Context) {
        self.found(None);
        // On a phone that would bring its keyboard over the list.
        if !phone::is_on(ctx) {
            ctx.memory_mut(|memory| memory.request_focus(field()));
        }
    }

    fn search(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (set, theme) = (view.set, view.set.theme);
        let id = field();
        let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.edge } else { theme.border };
        ui.painter().rect_stroke(place, RADIUS_MD, Theme::hairline(edge), StrokeKind::Inside);
        let mark = set.icon(icon::SEARCH, 14.0, theme.muted);
        ui.painter().galley(place.left_center() + vec2(11.0, -mark.size().y / 2.0), mark, theme.muted);
        let hint = set.words.say(SEARCH);
        let edit = TextEdit::singleline(&mut self.sought)
            .id(id)
            .font(Theme::text(Face::Text, TEXT_META, theme.foreground).font_id)
            .text_color(theme.foreground)
            .hint_text(egui::RichText::new(hint).color(theme.suggestion))
            .frame(Frame::NONE)
            .margin(Margin::symmetric(0, 5));
        let inside = place.with_min_x(place.left() + 33.0);
        let said =
            ui.put(inside, edit.desired_width(inside.width()).min_size(inside.size()).align(egui::Align2::LEFT_CENTER));
        let text = self.sought.clone();
        said.widget_info(|| named(hint, &text));
        if said.changed() {
            self.at = 0;
        }
        // Enter leaves the field as it is pressed.
        self.hears = (said.has_focus() || said.lost_focus()) && ui.memory(|memory| memory.top_modal_layer().is_none());
        if said.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            // Nothing is looked for: it does what it does everywhere else on the page.
            if self.sought.is_empty() {
                orders.push(Order::Leave);
            } else {
                self.sought.clear();
                said.request_focus();
            }
        }
        // The settings open to be searched.
        let now = ui.ctx().cumulative_pass_nr();
        let opens = mem::replace(&mut self.seen, now) + 1 < now;
        if opens && view.shown == Shown::Settings(Page::Home) && !phone::is_on(ui.ctx()) {
            said.request_focus();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, place: Rect, page: Page, orders: &mut Vec<Order>) {
        let words = view.set.words;
        if self.is_seeking() {
            let hears = mem::take(&mut self.hears);
            let place = (place, form::WIDE, "settings found");
            return form::page(ui, *view, place, (&mut self.written, orders), |form| {
                found::show(form, (&self.sought, hears), &mut self.at);
            });
        }
        let is_phone = phone::is_on(ui.ctx());
        let page = page.at(is_phone);
        let mut goal = self.goal.take();
        form::page(ui, *view, (place, form::WIDE, ("settings", page)), (&mut self.written, orders), |form| {
            which::title(form, page);
            policy::faults(form);
            form.goal = PLACES.iter().find(|(.., card)| goal == Some(card.0)).map(|(.., card)| words.say(*card));
            match page {
                Page::Mcp => self.servers.show(form),
                Page::Extensions => self.extensions.show(form),
                Page::Voice => self.voice.show(form),
                Page::Machines if self.machines.is_on_updates(form, goal) => {
                    others::above(form, page);
                    return updates::each::show(form);
                }
                Page::Machines => machines::show(form, &mut self.machines),
                _ => others::above(form, page),
            }
            for card in CARDS.iter().filter(|card| card.page.at(is_phone) == page) {
                card.show(form, &mut goal);
                others::under(form, card);
            }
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

fn tabs(ui: &mut Ui, view: &View, is_open: bool, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    ui.spacing_mut().item_spacing.y = APART;
    for (family, pages) in FAMILIES {
        if let Some(family) = family {
            let head = set.line(set.words.say(family), Theme::text(Face::Title, TEXT_META, theme.subtle), 200.0);
            let room = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover()).0;
            ui.painter().galley(room.left_bottom() + vec2(12.0, -12.5 - head.size().y / 2.0), head, theme.subtle);
        }
        for page in pages.iter().filter(|page| page.is_there(view)) {
            let on = is_open && matches!(view.shown, Shown::Settings(shown) if shown.at(false) == *page);
            if tab(ui, view, page.icon(), set.words.say(page.name()), on, page) {
                orders.push(Order::Setting(*page, None));
            }
        }
    }
}

/// A line of the list: its sign and its name. Says whether it was chosen.
fn tab(ui: &mut Ui, view: &View, sign: char, name: &str, on: bool, id: &Page) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let place = ui.allocate_exact_size(vec2(ui.available_width(), TAB), Sense::hover()).0;
    if on {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    let pressed = press(ui, ui.scope_id().with(("tab", id)), place, name, Look::Bare, theme);
    if on {
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_selected(true));
    }
    let mark = set.icon(sign, 16.0, if on { theme.accent_text } else { theme.subtle });
    ui.painter().galley(place.left_center() + vec2(13.0, -mark.size().y / 2.0), mark, theme.subtle);
    // Only the open page stands out, by its ground, its accent and its weight.
    let (face, ink) = if on { (Face::Medium, theme.foreground) } else { (Face::Text, theme.muted) };
    let name = set.line(name, Theme::text(face, form::TEXT_HEAD, ink), place.width() - 52.0);
    let at = place.left_center() + vec2(39.0, -name.size().y / 2.0);
    ui.painter().galley(at, name, ink);
    pressed.clicked()
}
