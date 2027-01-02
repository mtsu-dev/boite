//! What the "+" of the panel opens: every surface under its group, those used in this conversation first, with a field to
//! find one, and which of them a person wants there.

use super::{
    Linked, Surface, Tabs, Wish,
    apps::{HEADING, opens},
    coordination::LINKED,
    page,
};
use crate::{
    app::{Order, View},
    habits::Control,
    menu, phone,
    sheet::{Look, Setter, press},
    spelling::plain,
    terminal,
    texts::{CLOSE_NAMED, CUSTOMIZE, HIDE_BUTTON, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    web,
};
use api::panel_apps::Summary as AppSummary;
use egui::{
    Frame, Id, Key, Modifiers, Popup, PopupCloseBehavior, RectAlign, Response, ScrollArea, Sense, Ui, pos2, vec2,
};

const FIND: Text = Text("Find a panel", "Chercher un panneau");
const NONE: Text = Text("No panel matches", "Aucun panneau ne correspond");
const HIDDEN: Text = Text("{} is hidden from this list.", "Cette liste masque {}.");
const CHOOSE: Text = Text("Choose which panels this list offers", "Choisir les panneaux que cette liste propose");
const ALL_HIDDEN: Text =
    Text("Every card is hidden on this device.", "Toutes les cartes sont masquées sur cet appareil.");
const USED: Text = Text("Used in this conversation", "Utilisés dans cette conversation");
const GROUPS: [(Text, &[Surface]); 3] = [
    (
        Text("Work", "Travail"),
        &[Surface::Changes, Surface::Files, Surface::Design, Surface::Browser, OWN, Surface::Devices, Surface::Screen],
    ),
    (Text("Agents", "Agents"), &[Surface::Agents, Surface::Messages, Surface::Council]),
    (Text("Tools", "Outils"), &[Surface::Tasks, Surface::Incidents, Surface::Trace]),
];
const TERMINAL: Text =
    Text("A command line in the project's folder", "Une ligne de commande dans le dossier du projet");
const LINKS: Text = Text(
    "Let other agents find and message this conversation",
    "Laisser d'autres agents trouver cette conversation et lui écrire",
);
/// A new page of the person's own browser.
const OWN: Surface = Surface::Site(String::new());
/// How many of those used lead the list.
const LEAD: usize = 4;
const WIDE: f32 = 360.0;

#[derive(Default)]
pub struct Switcher {
    sought: String,
    /// The line that Enter takes.
    at: usize,
    /// It was open in the last frame.
    open: bool,
    /// It shows which surfaces are offered, to change that.
    picks: bool,
}

/// One line of the list.
struct Line {
    group: &'static str,
    mark: char,
    name: String,
    about: String,
    surface: Option<Surface>,
    /// What it had for a name before: said under the pointer, for who looks for that one.
    once: Option<Text>,
    does: Does,
}

enum Does {
    Order(Order),
    /// The letters, with who the conversation is linked with open.
    Links,
    /// Which surfaces are offered.
    Picks,
}

/// The names that some had for long.
const fn once(surface: &Surface) -> Option<Text> {
    match surface {
        Surface::Trace => Some(Text("{}, formerly Trace", "{}, anciennement Trace")),
        Surface::Tasks => Some(Text("{}, formerly Task manager", "{}, anciennement Gestionnaire de tâches")),
        Surface::Messages => Some(Text("{}, formerly Discussions", "{}, anciennement Discussions")),
        _ => None,
    }
}

/// What a surface holds.
fn role(surface: &Surface) -> Text {
    match surface {
        Surface::Agents => {
            Text("The helper agents this conversation started", "Les agents d'aide que cette conversation a lancés")
        }
        Surface::Changes => Text(
            "What this conversation changed in the code, file by file",
            "Ce que cette conversation a changé dans le code, fichier par fichier",
        ),
        Surface::Files => Text("Browse and read the project's files", "Parcourir et lire les fichiers du projet"),
        Surface::Browser => Text(
            "The web page this conversation and its agent look at",
            "La page web que regardent cette conversation et son agent",
        ),
        Surface::Devices => Text(
            "The screens of phones and emulators, to touch and write in",
            "Les écrans des téléphones et des émulateurs, pour y toucher et y écrire",
        ),
        Surface::Screen => {
            Text("The game or program the agent runs now, live", "Le jeu ou le programme que l'agent lance, en direct")
        }
        Surface::Tasks => Text(
            "This conversation's goal, loop, todos and watches",
            "Objectif, boucle, tâches et suivis de cette conversation",
        ),
        Surface::Messages => Text(
            "What this agent and other agents wrote each other",
            "Ce que cet agent et les autres agents se sont écrit",
        ),
        Surface::Council => Text(
            "What several agents say of one question before an answer",
            "Ce que plusieurs agents disent d'une question avant une réponse",
        ),
        Surface::Incidents => {
            Text("Incidents this agent created or resolved", "Les incidents créés ou résolus par cet agent")
        }
        Surface::Design => Text(
            "Review artboards and send pinned feedback to the chat",
            "Examiner les maquettes et envoyer les annotations dans la conversation",
        ),
        Surface::Site(_) => {
            Text("A web page of your own, with your sign-ins", "Une page web à vous, avec vos connexions")
        }
        _ => Text("The programs this conversation runs", "Les programmes que lance cette conversation"),
    }
}

/// The lines there are: those used first, newest first, then the others by group, the apps that the agents keep, and
/// what opens no surface.
fn lines(view: &View, tabs: &Tabs) -> Vec<Line> {
    let (store, words) = (view.store, view.set.words);
    let line = |group: Text, surface: &Surface| {
        let (mark, name, _) = surface.card(words);
        let order = Order::Panel(Wish::Show(surface.clone()));
        let (group, about) = (words.say(group), words.say(role(surface)).into());
        Line { group, mark, name, about, surface: Some(surface.clone()), once: once(surface), does: Does::Order(order) }
    };
    let front = tabs.front().map(Surface::listed);
    let used = tabs.used.iter().rev().chain(front.as_ref().filter(|_| tabs.used.is_empty()));
    let used = used
        .filter(|surface| **surface == OWN || Surface::shown(store).any(|one| one == *surface))
        .take(LEAD)
        .collect::<Vec<_>>();
    let mut lines = used.iter().map(|surface| line(USED, surface)).collect::<Vec<_>>();
    for (group, surfaces) in GROUPS {
        let is_there =
            |one: &Surface| if *one == OWN { web::draws() } else { Surface::shown(store).any(|own| own == one) };
        let rest = surfaces.iter().filter(|one| !used.contains(one) && is_there(one));
        lines.extend(rest.map(|surface| line(group, surface)));
    }
    let thread = view.shown.thread();
    let app = |app: &AppSummary| Line {
        group: words.say(HEADING),
        mark: if app.pinned { icon::PIN } else { icon::BLOCKS },
        name: app.name.clone(),
        about: app.mission.clone(),
        surface: Some(Surface::App(app.id)),
        once: None,
        does: thread.map_or(Does::Picks, |thread| Does::Order(opens(thread, app.id))),
    };
    lines.extend(store.apps.iter().filter(|_| thread.is_some()).map(app));
    let apart = |mark, name: &str, about: Text, once, does| {
        let (name, about) = (name.into(), words.say(about).into());
        Line { group: "", mark, name, about, surface: None, once, does }
    };
    if store.shows(Control::Terminal) {
        let shell = Does::Order(Order::Terminal(terminal::Wish::Toggle));
        lines.push(apart(icon::TERMINAL, "Terminal", TERMINAL, None, shell));
    }
    // The letters of a person who put them away are not in the list, and this opens them all the same.
    if thread.is_some() {
        let before = Text("{}, formerly Linked threads", "{}, anciennement Fils liés");
        lines.push(apart(icon::LINK, words.say(LINKED), LINKS, Some(before), Does::Links));
    }
    let before = Text("{}, formerly Choose the buttons", "{}, anciennement Choisir les boutons");
    lines.push(apart(icon::SLIDERS, words.say(CUSTOMIZE), CHOOSE, Some(before), Does::Picks));
    // No tab has a cross there.
    if let Some((_, name)) = super::strip::front(view, view.set.ctx, Some(tabs)).filter(|_| phone::is_on(view.set.ctx))
    {
        let shuts = Does::Order(Order::Panel(Wish::Shut));
        let name = words.fill(CLOSE_NAMED, &name);
        lines.push(Line {
            group: "",
            mark: icon::CLOSE,
            name,
            about: String::new(),
            surface: None,
            once: None,
            does: shuts,
        });
    }
    lines
}

impl Switcher {
    pub fn show(&mut self, button: &Response, view: &View, tabs: &Tabs, orders: &mut Vec<Order>) {
        let popup = menu::fixed(Popup::menu(button), button).align(RectAlign::BOTTOM_END).gap(6.0);
        let frame = Frame::popup(&button.ctx.style_of(button.ctx.theme())).corner_radius(RADIUS_LG).inner_margin(6);
        let popup = popup.frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let shown = menu::shows(popup, |ui| {
            ui.set_width(menu::wide(ui, WIDE));
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.picks { self.choose(ui, view, orders) } else { self.list(ui, view, tabs, orders) }
        });
        if !shown && self.open {
            *self = Self::default();
        }
    }

    /// Opens it at what it offers.
    fn customize(&mut self, ui: &Ui, button: Id) {
        self.picks = true;
        Popup::open_id(ui.ctx(), button.with("popup"));
    }

    fn list(&mut self, ui: &mut Ui, view: &View, tabs: &Tabs, orders: &mut Vec<Order>) {
        let (set, store, words) = (view.set, view.store, view.set.words);
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (up, down, enter) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
        // A popup has little height of its own. Said before the first thing in it: what follows begins at the top.
        ui.set_max_height((ui.ctx().content_rect().height() - 124.0).min(676.0));
        let place = ui.allocate_exact_size(vec2(menu::wide(ui, WIDE), 34.0), Sense::hover()).0;
        let before = self.sought.clone();
        page::field(ui, set, place, (icon::SEARCH, words.say(FIND)), &mut self.sought);
        // On a phone that would bring its keyboard over the list.
        if !self.open && !phone::is_on(ui.ctx()) {
            ui.memory_mut(|memory| memory.request_focus(page::field_id(words.say(FIND))));
        }
        let wanted = plain(self.sought.trim());
        let mut lines = lines(view, tabs);
        lines.retain(|line| plain(&format!("{} {}", line.name, line.about)).contains(&wanted));
        let mut hidden = Surface::there(store).filter(|one| !one.is_shown(store));
        let away = lines.is_empty().then(|| hidden.find(|one| plain(&one.card(words).1).contains(&wanted)));
        if let Some(away) = away {
            note(ui, set, &away.map_or(words.say(NONE).into(), |away| words.fill(HIDDEN, away.card(words).1)));
            lines = self::lines(view, tabs);
            lines.retain(|line| away.is_some() && matches!(line.does, Does::Picks));
        }
        if before != self.sought || !self.open {
            // One that is named so goes before one that only speaks of it.
            self.at = lines.iter().position(|line| plain(&line.name).contains(&wanted)).unwrap_or_default();
        }
        let count = lines.len().max(1);
        self.at = (self.at.min(count - 1) + usize::from(down) + (count - 1) * usize::from(up)) % count;
        let mut taken = enter.then_some(self.at);
        ScrollArea::vertical().show(ui, |ui| {
            let mut group = "";
            for (nth, line) in lines.iter().enumerate() {
                if line.group != group {
                    group = line.group;
                    if group.is_empty() { menu::rule(ui, set) } else { menu::head(ui, set, group) }
                }
                let front = line.surface.is_some() && tabs.front().map(Surface::listed) == line.surface;
                let mut row = row(ui, set, (nth, line), (nth == self.at, front));
                if let Some(once) = line.once {
                    row = row.on_hover_text(words.fill(once, &line.name));
                }
                if line.mark == icon::TERMINAL {
                    row = row.on_hover_text(store.chords.hint(&line.about, "terminal", words.french));
                }
                if row.clicked() {
                    taken = Some(nth);
                }
                if nth == self.at && (up || down) {
                    row.scroll_to_me(None);
                }
                if row.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.at = nth;
                }
                self.picks |= row.secondary_clicked() && line.surface.as_ref().is_some_and(|one| one.is_offered());
            }
        });
        self.open = true;
        match taken.filter(|at| *at < lines.len()).map(|at| lines.swap_remove(at).does) {
            Some(Does::Order(order)) => {
                orders.push(order);
                ui.close();
            }
            Some(Does::Links) => {
                if let Some(thread) = view.shown.thread() {
                    let mut linked = Linked::of(ui.ctx(), thread);
                    linked.is_open = true;
                    linked.stay(ui.ctx(), thread);
                }
                orders.push(Order::Panel(Wish::Show(Surface::Messages)));
                ui.close();
            }
            Some(Does::Picks) => self.picks = true,
            None => {}
        }
    }

    /// Which surfaces the list offers.
    fn choose(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        self.open = true;
        if menu::choice(ui, set, false, words.say(CUSTOMIZE), Some(words.say(CHOOSE))) {
            self.picks = false;
            self.open = false;
        }
        menu::rule(ui, set);
        for surface in Surface::there(view.store) {
            let on = surface.is_shown(view.store);
            if menu::choice(ui, set, on, &surface.card(words).1, Some(words.say(role(surface)))) {
                orders.extend(surface.turned(view.store));
            }
        }
    }

    /// What the second button opens on a tile.
    pub fn beside(
        &mut self,
        ui: &Ui,
        tile: &Response,
        (view, button): (&View, Id),
        card: &Surface,
        orders: &mut Vec<Order>,
    ) {
        let set = view.set;
        menu::beside(ui, tile, |ui| {
            if menu::item(ui, set, icon::EYE_OFF, set.words.say(HIDE_BUTTON)) {
                orders.extend(card.turned(view.store));
            }
            if menu::item(ui, set, icon::SLIDERS, set.words.say(CUSTOMIZE)) {
                self.customize(ui, button);
            }
        });
    }

    /// In the place of the tiles once a person put them all away.
    pub fn none(&mut self, ui: &mut Ui, view: &View, button: Id) {
        note(ui, view.set, view.set.words.say(ALL_HIDDEN));
        if menu::item(ui, view.set, icon::SLIDERS, view.set.words.say(CUSTOMIZE)) {
            self.customize(ui, button);
        }
    }
}

fn note(ui: &mut Ui, set: &Setter, text: &str) {
    let format = Theme::text(Face::Text, TEXT_BODY, set.theme.muted);
    let said = set.text(text, format, ui.available_width() - 24.0);
    let place = ui.allocate_response(said.size() + vec2(24.0, 20.0), Sense::hover());
    place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().galley(place.rect.min + vec2(12.0, 10.0), said, set.theme.muted);
}

/// The name of a surface over what it holds. The one that Enter takes is lit, the one in front is ticked.
fn row(ui: &mut Ui, set: &Setter, (nth, line): (usize, &Line), (lit, front): (bool, bool)) -> Response {
    let theme = set.theme;
    let room = menu::wide(ui, WIDE) - 44.0 - if front { 34.0 } else { 10.0 };
    let name = set.line(&*line.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), room);
    let about = set.text(&*line.about, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let tall = name.size().y + 2.0 + about.size().y;
    let place = ui.allocate_exact_size(vec2(menu::wide(ui, WIDE), tall + 12.0), Sense::hover()).0;
    let pressed = press(ui, ui.scope_id().with((nth, line.group, &line.name)), place, &line.name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*line.about));
    if lit {
        ui.painter().rect_filled(place, crate::theme::RADIUS_MD, theme.hover);
    }
    let mark = set.icon(line.mark, 18.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 21.0, place.center().y) - mark.size() / 2.0, mark, theme.muted);
    let at = pos2(place.left() + 44.0, place.center().y - tall / 2.0);
    let below = at + vec2(0.0, name.size().y + 2.0);
    ui.painter().galley(at, name, theme.foreground);
    ui.painter().galley(below, about, theme.muted);
    if front {
        let check = set.icon(icon::CHECK, 14.0, theme.accent_text);
        ui.painter().galley(place.right_center() - vec2(18.0, 0.0) - check.size() / 2.0, check, theme.accent_text);
    }
    pressed
}
