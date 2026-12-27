//! What the "+" of the panel opens: every surface under its group, those used in this conversation first, with a field to
//! find one, and which of them a person wants there.

use super::{Surface, Tabs, Wish, page};
use crate::{
    app::{Order, View},
    menu,
    sheet::{Look, Setter, press},
    spelling::plain,
    store::Store,
    terminal,
    texts::{CUSTOMIZE, HIDE_BUTTON, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    web,
    words::Words,
};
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
        &[Surface::Changes, Surface::Files, Surface::Design, Surface::Browser, OWN, Surface::Devices],
    ),
    (Text("Agents", "Agents"), &[Surface::Agents, Surface::Messages, Surface::Council]),
    (Text("Tools", "Outils"), &[Surface::Tasks, Surface::Incidents, Surface::Trace]),
];
const TERMINAL: Text =
    Text("A command line in the project's folder", "Une ligne de commande dans le dossier du projet");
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
    about: &'static str,
    surface: Option<Surface>,
    order: Option<Order>,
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

/// The lines there are: those used first, newest first, then the others by group.
fn lines(store: &Store, tabs: &Tabs, words: &Words) -> Vec<Line> {
    let line = |group: Text, surface: &Surface| {
        let (mark, name, _) = surface.card(words);
        let order = Order::Panel(Wish::Show(surface.clone()));
        let (group, about) = (words.say(group), words.say(role(surface)));
        Line { group, mark, name, about, surface: Some(surface.clone()), order: Some(order) }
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
    let shell = Order::Terminal(terminal::Wish::Toggle);
    let (mark, about) = (icon::TERMINAL, words.say(TERMINAL));
    lines.push(Line { group: "", mark, name: "Terminal".into(), about, surface: None, order: Some(shell) });
    let (mark, name) = (icon::SLIDERS, words.say(CUSTOMIZE).into());
    lines.push(Line { group: "", mark, name, about: words.say(CHOOSE), surface: None, order: None });
    lines
}

impl Switcher {
    pub fn show(&mut self, button: &Response, view: &View, tabs: &Tabs, orders: &mut Vec<Order>) {
        let popup = menu::fixed(Popup::menu(button), button).align(RectAlign::BOTTOM_END).gap(6.0);
        let frame = Frame::popup(&button.ctx.style_of(button.ctx.theme())).corner_radius(RADIUS_LG).inner_margin(6);
        let shown = popup.frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(WIDE);
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.picks { self.choose(ui, view, orders) } else { self.list(ui, view, tabs, orders) }
        });
        if shown.is_none() && self.open {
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
        let place = ui.allocate_exact_size(vec2(WIDE, 34.0), Sense::hover()).0;
        let before = self.sought.clone();
        page::field(ui, set, place, (icon::SEARCH, words.say(FIND)), &mut self.sought);
        if !self.open {
            ui.memory_mut(|memory| memory.request_focus(page::field_id(words.say(FIND))));
        }
        let wanted = plain(self.sought.trim());
        let mut lines = lines(store, tabs, words);
        let last = lines.len() - 1;
        lines.retain(|line| plain(&format!("{} {}", line.name, line.about)).contains(&wanted));
        let mut hidden = Surface::there(store).filter(|one| !one.is_shown(store));
        let away = lines.is_empty().then(|| hidden.find(|one| plain(&one.card(words).1).contains(&wanted)));
        if let Some(away) = away {
            note(ui, set, &away.map_or(words.say(NONE).into(), |away| words.fill(HIDDEN, away.card(words).1)));
            lines = self::lines(store, tabs, words).into_iter().skip(last).filter(|_| away.is_some()).collect();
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
                let row = row(ui, set, line, (nth == self.at, front));
                if row.clicked() {
                    taken = Some(nth);
                }
                if nth == self.at && (up || down) {
                    row.scroll_to_me(None);
                }
                if row.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.at = nth;
                }
                self.picks |= row.secondary_clicked() && line.surface.is_some();
            }
        });
        self.open = true;
        match taken.filter(|at| *at < lines.len()).map(|at| lines.swap_remove(at).order) {
            Some(Some(order)) => {
                orders.push(order);
                ui.close();
            }
            Some(None) => self.picks = true,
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
fn row(ui: &mut Ui, set: &Setter, line: &Line, (lit, front): (bool, bool)) -> Response {
    let theme = set.theme;
    let room = WIDE - 44.0 - if front { 34.0 } else { 10.0 };
    let name = set.line(&*line.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), room);
    let about = set.text(line.about, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let tall = name.size().y + 2.0 + about.size().y;
    let place = ui.allocate_exact_size(vec2(WIDE, tall + 12.0), Sense::hover()).0;
    let pressed = press(ui, ui.scope_id().with((line.group, &line.name)), place, &line.name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(line.about));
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
