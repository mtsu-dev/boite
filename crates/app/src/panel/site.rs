//! A page of a person's own browser: where it is, the ways through it and whose sign-ins it has. The system draws the
//! page itself, under that.

use super::{
    Asks, Pane, Surface,
    apps::APP,
    browser::address,
    file::percent,
    page::{field, field_id},
};
use crate::{
    app::{HOME, Order, View},
    menu,
    pages::{
        Page,
        browser::{CARD, FIRST, profiles},
    },
    sheet::{Look, icon_button, press, spinner},
    texts::{BACK, DEFAULT, FORWARD, OPEN_OUTSIDE, PRIVATE, RELOAD, Text, UNTITLED_PAGE},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    web::{self, Deed, Opening, Profile, Seen, Source, seen},
    zoom,
};
use egui::{
    Context, Id, Key, Modifiers, Rect, Role, Sense,
    StrokeKind::Inside,
    TextEdit, Ui, WidgetInfo, pos2,
    text::{CCursor, CCursorRange},
    vec2,
};

pub const OWN: Text = Text("Your browser", "Votre navigateur");
const ADDRESS: Text = Text("Search or enter URL", "Rechercher ou saisir une URL");
const BAD_ADDRESS: Text = Text(
    "Enter a valid HTTP or HTTPS address, or a search query.",
    "Saisissez une adresse HTTP ou HTTPS valide, ou une recherche.",
);
const LOADING: Text = Text("Loading page", "Chargement de la page");
const FAILED: Text = Text("The page could not be opened. {}", "La page n'a pas pu être ouverte. {}");
const POINT: Text = Text("Reference an element", "Référencer un élément");
const PICKING: Text =
    Text("Select an element in the page. Escape cancels.", "Sélectionnez un élément dans la page. Échap annule.");
const RESET_ZOOM: Text = Text("Reset page zoom", "Réinitialiser le zoom de la page");
const PROFILE: Text = Text("Browser profile: {}", "Profil du navigateur\u{a0}: {}");
const NEW_IN: Text = Text("New tab in {}", "Nouvel onglet dans {}");
const NEW_PRIVATE: Text = Text("New private tab", "Nouvel onglet privé");
const MANAGE: Text = Text("Manage browser profiles", "Gérer les profils du navigateur");

const BAR: f32 = 44.0;
/// How large a page can be shown.
const ZOOMS: [f32; 10] = [0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The icon and the name of a surface on its tab: a page has those it gives itself.
pub fn named(ctx: &Context, surface: &Surface, view: &View) -> (char, String) {
    if let Surface::App(id) = surface {
        let app = view.store.apps.iter().find(|app| app.id == *id);
        return (icon::BLOCKS, app.map_or_else(|| view.set.words.say(APP).into(), |app| app.name.clone()));
    }
    let Surface::Site(page) = surface else {
        let (mark, name, _) = surface.card(view.set.words);
        return (mark, name);
    };
    let site = seen(ctx, page).unwrap_or_default().site;
    let title = if site.title.trim().is_empty() { address::host(&site.url) } else { site.title.trim() };
    let name = if title.is_empty() { view.set.words.say(UNTITLED_PAGE) } else { title };
    (mark(page), name.into())
}

fn mark(page: &str) -> char {
    if web::profile(page) == web::PRIVATE { icon::MASK } else { icon::GLOBE }
}

pub struct Own {
    page: String,
    /// What is written over the address, until it is gone to.
    draft: Option<String>,
    /// It names no page.
    wrong: bool,
    /// The address has the keyboard, and had it once.
    writes: bool,
    begun: bool,
}

impl Own {
    pub const fn of(page: String) -> Self {
        Self { page, draft: None, wrong: false, writes: false, begun: false }
    }

    /// The ways through the page, its address, its profile and how large it shows.
    fn bar(&mut self, ui: &mut Ui, view: &View, bar: Rect, seen: &Seen, orders: &mut Vec<Order>) {
        let (set, words, middle) = (view.set, view.set.words, bar.center().y);
        let is_open = !seen.site.url.is_empty();
        let ways = [
            (icon::ARROW_LEFT, BACK, Deed::Step(false), seen.ways.0),
            (icon::ARROW_RIGHT, FORWARD, Deed::Step(true), seen.ways.1),
            (icon::REFRESH, RELOAD, Deed::Reload, is_open),
        ];
        for (nth, (mark, name, deed, on)) in ways.into_iter().enumerate() {
            let at = pos2(bar.left() + 24.0 + nth as f32 * 32.0, middle);
            if seen.loads && mark == icon::REFRESH {
                spinner(ui, at, 6.0, set.theme.accent_text);
                let place = Rect::from_center_size(at, vec2(30.0, 30.0));
                let held = ui.interact(place, Id::unique("page loads"), Sense::hover());
                held.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.say(LOADING)));
                held.on_hover_text(words.say(LOADING));
            } else if icon_button(ui, set, at, mark, 15.0, words.say(name), on) {
                orders.push(deed.to(&self.page));
            }
        }
        let mut right = bar.right() - 24.0;
        if icon_button(ui, set, pos2(right, middle), icon::OUT, 15.0, words.say(OPEN_OUTSIDE), is_open) {
            orders.push(Order::Visit(seen.site.url.clone()));
        }
        right -= 32.0;
        self.jar(ui, view, pos2(right, middle), orders);
        right -= 20.0;
        if seen.site.zoom != 1.0 {
            let said = percent(words, seen.site.zoom);
            let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.muted), 60.0);
            let place =
                Rect::from_min_max(pos2(right - said.size().x - 12.0, middle - 14.0), pos2(right, middle + 14.0));
            let name = words.say(RESET_ZOOM);
            if press(ui, Id::unique("page as it is"), place, name, Look::Bare, set.theme).on_hover_text(name).clicked()
            {
                orders.push(Deed::Zoom(1.0).to(&self.page));
            }
            ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.muted);
            right = place.left() - 6.0;
        }
        right -= 16.0;
        if seen.picks {
            let ring = Rect::from_center_size(pos2(right, middle), vec2(28.0, 28.0));
            ui.painter().rect(ring, RADIUS_MD, set.theme.accent_soft, Theme::hairline(set.theme.accent), Inside);
        }
        let points = icon_button(ui, set, pos2(right, middle), icon::POINT, 15.0, words.say(POINT), is_open);
        if points || seen.picks && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            orders.push(Deed::Pick.to(&self.page));
        }
        right -= 18.0;
        let place = Rect::from_min_max(pos2(bar.left() + 108.0, middle - 16.0), pos2(right, middle + 16.0));
        self.address(ui, view, place, seen, orders);
        self.zooms(ui, bar, seen.site.zoom, orders);
    }

    /// Where the page is, or where to go.
    fn address(&mut self, ui: &mut Ui, view: &View, place: Rect, seen: &Seen, orders: &mut Vec<Order>) {
        let hint = view.set.words.say(ADDRESS);
        let id = field_id(hint);
        if !std::mem::replace(&mut self.begun, true) && seen.site.url.is_empty() {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let mut text = self.draft.clone().unwrap_or_else(|| seen.site.url.clone());
        let before = text.clone();
        let entered = field(ui, view.set, place, (icon::GLOBE, hint), &mut text);
        if text != before {
            (self.draft, self.wrong) = (Some(text.clone()), false);
        }
        let writes = ui.memory(|memory| memory.has_focus(id));
        if writes && !self.writes {
            // All of it, for another one to take its place.
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
        }
        let left = std::mem::replace(&mut self.writes, writes) && !writes;
        if entered {
            match address::read(&text, address::search(view.store)) {
                Some(url) => {
                    (self.draft, self.wrong) = (None, false);
                    orders.extend([Deed::Go(url).to(&self.page), Order::Reply]);
                }
                None => {
                    self.wrong = true;
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
            }
        } else if left && ui.input(|input| input.key_pressed(Key::Escape)) {
            (self.draft, self.wrong) = (None, false);
            orders.push(Order::Reply);
        }
    }

    /// Whose sign-ins the page has, and another tab with those of any.
    fn jar(&self, ui: &Ui, view: &View, center: egui::Pos2, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let all = profiles(view.machines.store(HOME).unwrap_or(view.store));
        let on = web::profile(&self.page);
        let own = all.iter().map(|one| (&*one.id.0, &*one.name.0));
        let all: Vec<_> = [(FIRST, words.say(DEFAULT))].into_iter().chain(own).collect();
        let name = all.iter().find(|(id, _)| *id == on).map_or(words.say(PRIVATE), |(_, name)| name);
        let sign = if on == web::PRIVATE { icon::MASK } else { icon::COOKIE };
        let button = menu::small(ui, set, Id::unique("page profile"), center, sign, &words.fill(PROFILE, name));
        menu::under(&button, |ui| {
            let mut tab = |ui: &Ui, id: &str| {
                ui.close();
                orders.push(Deed::Tab(id.into(), String::new()).to(&self.page));
            };
            for (id, name) in &all {
                if menu::choice(ui, set, *id == on, &words.fill(NEW_IN, name), None) {
                    tab(ui, id);
                }
            }
            if menu::choice(ui, set, on == web::PRIVATE, words.say(NEW_PRIVATE), None) {
                tab(ui, web::PRIVATE);
            }
            menu::rule(ui, set);
            if menu::item(ui, set, icon::SLIDERS, words.say(MANAGE)) {
                ui.close();
                orders.push(Order::Setting(Page::Browser, Some(CARD.0)));
            }
        });
    }

    /// The keys that make the page larger or smaller, while the keyboard is in the bar.
    fn zooms(&self, ui: &Ui, bar: Rect, zoom: f32, orders: &mut Vec<Order>) {
        let held = ui.memory(|memory| memory.focused()).and_then(|id| ui.ctx().read_response(id));
        if !held.is_some_and(|held| bar.contains(held.rect.center())) {
            return;
        }
        zoom::Own::Keys.keep(ui.ctx());
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, key));
        let at = ZOOMS.iter().position(|one| *one == zoom).unwrap_or(4);
        let to = if pressed(Key::Plus) || pressed(Key::Equals) {
            ZOOMS[(at + 1).min(ZOOMS.len() - 1)]
        } else if pressed(Key::Minus) {
            ZOOMS[at.saturating_sub(1)]
        } else if pressed(Key::Num0) {
            1.0
        } else {
            return;
        };
        if to != zoom {
            orders.push(Deed::Zoom(to).to(&self.page));
        }
    }
}

impl Pane for Own {
    fn ask(&mut self, _: &Asks) {}

    fn flip(&mut self, _: &str, _: &Asks) {}

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, theme, whole) = (view.set, view.set.theme, ui.max_rect());
        let seen = seen(ui.ctx(), &self.page).unwrap_or_default();
        let (bar, mut room) = whole.split_top_bottom_at_y(whole.top() + BAR);
        self.bar(ui, view, bar, &seen, orders);
        ui.painter().hline(room.x_range(), room.top() - 0.5, Theme::hairline(theme.border));
        let failed = seen.problem.as_ref().map(|why| set.words.fill(FAILED, why));
        let wrong = self.wrong.then(|| set.words.say(BAD_ADDRESS).to_string()).or(failed);
        let notice = seen.picks.then_some(PICKING).or(seen.notice).map(|said| set.words.say(said).to_string());
        let ink = if wrong.is_some() { theme.danger } else { theme.muted };
        if let Some(said) = wrong.or(notice) {
            let text = set.text(&*said, Theme::text(Face::Text, TEXT_META, ink), room.width() - 28.0);
            let place = Rect::from_min_size(room.min + vec2(14.0, 8.0), text.size());
            let held = ui.interact(place, Id::unique("page refused"), Sense::hover());
            held.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
            ui.painter().galley(place.min, text, ink);
            room.min.y = place.bottom() + 8.0;
        }
        if seen.site.url.is_empty() {
            return;
        }
        let name = named(ui.ctx(), &Surface::Site(self.page.clone()), view).1;
        let room = web::floor(ui, &self.page, &name, room, theme, orders);
        let profile = Profile::from(web::profile(&self.page));
        web::stand(ui, &self.page, Opening { source: Source::Address(seen.site.url), profile }, room);
    }
}
