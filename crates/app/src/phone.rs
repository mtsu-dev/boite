//! What stands around the one page that a phone has room for: a head over it, and at its foot the ways to the others. The
//! pages are those of every window.

use crate::{
    app::{HOME, Order, Shown, View},
    foot, home, limits,
    limits::tone::Tone,
    menu,
    mochis::{self, MOCHIS, sheet},
    naming::Named,
    pages::{Page, which},
    panel::{self, Surface, Wish},
    people,
    search::Sought,
    sheet::{Look, Setter, ink, press},
    sidebar::{self, Sidebar},
    texts::{ACTIONS_OF, ACTIVITY, ADD_PROJECT, BACK, DISPLAY, NEW, NEW_CONVERSATION, SETTINGS, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    titlebar::SEARCH,
};
use egui::{
    Color32, Context, FontId, Id, Rect, Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

/// How tall the head is, and the foot.
pub const HEAD: f32 = 61.0;
const FOOT: f32 = 67.0;
/// The air on both sides of a list.
pub const AIR: f32 = 12.0;
/// Beside the box where a person writes, and under it.
pub const BOX: Vec2 = vec2(8.0, 10.0);
/// What a finger meets, and the sign in it.
pub const BUTTON: f32 = 44.0;
const SIGN: f32 = 18.0;
const CONVERSATIONS: Text = Text("Conversations", "Conversations");
const LIMITS: Text = Text("Limits", "Limites");
const CLEAR_SEARCH: Text = Text("Clear search", "Effacer la recherche");
const PANELS: Text = Text("Panels", "Panneaux");

/// One of the lists that the foot leads to. Activity is a page of its own in every window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Conversations,
    Limits,
    Activity,
    Mochis,
}

impl Place {
    const ALL: [(Self, char, Text); 4] = [
        (Self::Conversations, icon::LETTER, CONVERSATIONS),
        (Self::Limits, icon::GAUGE, LIMITS),
        (Self::Activity, icon::INBOX, ACTIVITY),
        (Self::Mochis, icon::BOT, MOCHIS),
    ];

    fn name(self) -> Text {
        Self::ALL.iter().find(|(place, ..)| *place == self).map_or(CONVERSATIONS, |(.., name)| *name)
    }
}

/// Whether a window of this size has room for one page only, as `packages/ui/src/App.svelte` has it: a phone held
/// upright, or on its side.
pub fn is_one(size: Vec2) -> bool {
    size.x < 720.0 || crate::over::is_touched() && size.x <= 960.0 && size.y <= 500.0
}

/// Whether the window has room for one page only. A desktop shows its list beside the page, however narrow it is. What
/// the bars and the keyboard of an Android are over counts too, or it would change as a person begins to write.
pub fn is_on(ctx: &Context) -> bool {
    let room = if cfg!(target_os = "android") { ctx.viewport_rect() } else { ctx.content_rect() };
    cfg!(afar) && is_one(room.size())
}

/// How tall the foot is now: a keyboard takes its room.
pub fn foot_tall() -> f32 {
    if crate::over::is_typed() { 0.0 } else { FOOT }
}

/// How much taller a line of a list is for a finger, and the size of its text.
pub fn grown(ctx: &Context) -> (f32, f32) {
    if is_on(ctx) { (6.0, 16.0) } else { (0.0, TEXT_BODY) }
}

/// The ground of a head, which gives its middle.
fn bar(ui: &Ui, theme: &Theme) -> Rect {
    let bar = ui.max_rect().with_max_y(ui.max_rect().top() + HEAD);
    ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Theme::hairline(theme.border));
    bar.with_max_y(bar.bottom() - 1.0)
}

pub fn button(ui: &Ui, set: &Setter, id: &str, center: egui::Pos2, (mark, name): (char, &str)) -> Response {
    let place = Rect::from_center_size(center, Vec2::splat(BUTTON));
    let pressed = press(ui, Id::unique(id), place, name, Look::Bare, set.theme);
    let ink = ink(ui, &pressed, set.theme);
    let mark = set.icon(mark, SIGN, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}

/// The head of a list: its name, then what sorts it, what looks through it, what begins, and the settings.
pub fn over_list(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, place: Place, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let bar = bar(ui, theme);
    let (middle, mut right) = (bar.center().y, bar.right() - 34.0);
    if place != Place::Mochis {
        sidebar.seeks_mochi(false);
    }
    let field = Rect::from_min_max(pos2(bar.left() + AIR, middle - 22.0), pos2(bar.right() - 62.0, middle + 22.0));
    if sidebar.sought_mochi(ui, set, field) {
        let ends = button(ui, set, "end of search", pos2(right, middle), (icon::CLOSE, words.say(CLEAR_SEARCH)));
        if ends.clicked() {
            sidebar.seeks_mochi(false);
        }
        return;
    }
    if button(ui, set, "settings", pos2(right, middle), (icon::GEAR, words.say(SETTINGS))).clicked() {
        orders.push(Order::Setting(Page::Home, None).on(HOME));
    }
    right -= 20.0;
    let has_contacts = people::is_on(view.store);
    if has_contacts {
        contacts(ui, view, pos2(right - 24.0, middle), orders);
        right -= 44.0;
    }
    let makes = place == Place::Mochis && !view.store.guest;
    let (named, said) = (words.say(place.name()), |size| Theme::text(Face::Title, size, theme.foreground));
    let mut title = set.line(named, said(20.0), f32::INFINITY);
    // What stands beside it, the smallest that it gets.
    let beside = match place {
        Place::Conversations => 40.0 + 2.0 * BUTTON,
        Place::Mochis if makes => 24.0 + BUTTON + BUTTON / 2.0,
        Place::Mochis | Place::Activity => 24.0 + BUTTON / 2.0,
        Place::Limits => 0.0,
    };
    // The buttons are wider than their signs, by more than this.
    let room = (right - beside + 8.0 - bar.left() - AIR).max(0.0);
    if title.size().x > room {
        title = set.line(named, said(18.0), room);
    }
    let end = bar.left() + AIR + title.size().x;
    if makes {
        let more = button(ui, set, "new mochi", pos2(right - 24.0, middle), (icon::PLUS, words.say(sheet::NEW)));
        menu::under(&more, |ui| sidebar::mochis::making(ui, view, orders));
    }
    if matches!(place, Place::Mochis | Place::Activity) {
        let away = if makes { 68.0 } else { 24.0 };
        let search = button(ui, set, "search", pos2(right - away, middle), (icon::SEARCH, words.say(SEARCH)));
        if search.clicked() && place == Place::Mochis {
            sidebar.seeks_mochi(true);
        } else if search.clicked() {
            orders.push(Order::Seek(Sought::Conversation));
        }
    }
    if place == Place::Conversations {
        // The word of it goes with the contacts, as wide as the screen is.
        let least = if has_contacts { f32::INFINITY } else { end + 2.0 * BUTTON + 8.0 };
        right = new(ui, view, (least, pos2(right, middle)), orders);
        let search = button(ui, set, "search", pos2(right - BUTTON / 2.0, middle), (icon::SEARCH, words.say(SEARCH)));
        if search.clicked() {
            orders.push(Order::Seek(Sought::Conversation));
        }
        let options =
            button(ui, set, "options", pos2(right - 1.5 * BUTTON, middle), (icon::FILTER, words.say(DISPLAY)));
        sidebar.options(&options, view, orders);
    }
    let at = pos2(bar.left() + AIR, middle - title.size().y / 2.0);
    says(ui, "list", Rect::from_min_size(at, title.size()), named);
    ui.painter().galley(at, title, theme.foreground);
}

/// Has a title that is painted be one that a reader of the screen finds on a phone.
pub fn says(ui: &Ui, what: &str, place: Rect, title: &str) {
    if !is_on(ui.ctx()) {
        return;
    }
    let said = ui.interact(place, Id::unique(("title of", what)), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
}

/// The way to the contacts, with how many of their messages nobody read.
fn contacts(ui: &Ui, view: &View, center: egui::Pos2, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let unread = people::unread(view);
    let name = words.say(people::CONTACTS);
    let told = if unread > 0 { format!("{name}, {}", words.fill(people::UNREAD, unread)) } else { name.into() };
    if button(ui, set, "contacts", center, (icon::CREW, &told)).clicked() {
        orders.push(Order::Show(Shown::People));
    }
    if unread > 0 {
        let count = set.line(foot::few(unread as usize), Theme::text(Face::Title, 11.0, theme.foreground), 40.0);
        let at = center + vec2(10.0, -10.0);
        let room = Rect::from_center_size(at, vec2((count.size().x + 8.0).max(16.0), 16.0));
        ui.painter().rect(room, 8, theme.surface_3, Theme::hairline(theme.border), StrokeKind::Outside);
        ui.painter().galley(room.center() - count.size() / 2.0, count, theme.foreground);
    }
}

/// The one button with a colour, whose word goes when that would come under `least`. Gives where it begins.
fn new(ui: &Ui, view: &View, (least, right): (f32, egui::Pos2), orders: &mut Vec<Order>) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let Some(next) = view.next() else { return right.x };
    let word = set.line(words.say(NEW), Theme::text(Face::Medium, 14.0, theme.accent_ink), f32::INFINITY);
    let long = word.size().x + 41.0;
    let is_long = right.x - long > least;
    let wide = if is_long { long } else { 40.0 };
    let place = Rect::from_min_max(right - vec2(wide, 20.0), right + vec2(0.0, 20.0));
    let pressed = press(ui, Id::unique("new"), place, words.say(NEW), Look::Primary, theme);
    let sign = set.icon(icon::PLUS, 16.0, theme.accent_ink);
    let at = if is_long { place.left() + 17.0 } else { place.center().x };
    ui.painter().galley(pos2(at, right.y) - sign.size() / 2.0, sign, theme.accent_ink);
    if is_long {
        ui.painter().galley(pos2(place.left() + 30.0, right.y - word.size().y / 2.0), word, theme.accent_ink);
    }
    menu::under(&pressed, |ui| {
        if menu::item(ui, set, icon::MESSAGE_PLUS, words.say(NEW_CONVERSATION)) {
            orders.push(Order::Show(next));
        }
        if menu::item(ui, set, icon::FOLDER_PLUS, words.say(ADD_PROJECT)) {
            orders.push(Order::Browse(None));
        }
    });
    place.left()
}

/// The head of the list of the settings, which leads back to that of the conversations.
pub fn over_settings(ui: &Ui, view: &View, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let bar = bar(ui, theme);
    let middle = bar.center().y;
    if button(ui, set, "back", pos2(bar.left() + 30.0, middle), (icon::ARROW_LEFT, words.say(BACK))).clicked() {
        orders.push(Order::Leave);
    }
    let title = set.line(words.say(SETTINGS), Theme::text(Face::Title, 20.0, theme.foreground), f32::INFINITY);
    let at = pos2(bar.left() + 56.0, middle - title.size().y / 2.0);
    says(ui, "settings", Rect::from_min_size(at, title.size()), words.say(SETTINGS));
    ui.painter().galley(at, title, theme.foreground);
}

/// The head of what was chosen: the way back, what it is and where, its panels and what can be done with it.
pub fn over_page(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let open = sidebar.kept.panel.over(view.shown);
    if open.is_some() {
        // The head is that of the panel too.
        ui.painter().rect_filled(ui.max_rect().with_max_y(ui.max_rect().top() + HEAD), 0, theme.card);
    }
    let bar = bar(ui, theme);
    let (middle, left, right) = (bar.center().y, bar.left() + 58.0, bar.right() - 30.0);
    let over = if let Shown::Settings(page) = view.shown { page.over() } else { None };
    if button(ui, set, "back", pos2(bar.left() + 30.0, middle), (icon::ARROW_LEFT, words.say(BACK))).clicked() {
        if let Some(page) = over {
            return orders.push(Order::Setting(page, None));
        }
        if let Some(wish) = open {
            return orders.push(Order::Panel(wish));
        }
        sidebar.goes_back(view, orders);
    }
    let project = view.project().and_then(|id| view.store.project(id)).map(|project| &*project.name);
    let page = match view.shown {
        Shown::Activity => Some(ACTIVITY),
        Shown::Incidents => Some(crate::incidents::INCIDENTS),
        Shown::People => Some(people::CONTACTS),
        _ => None,
    };
    if let Shown::Settings(page) = view.shown {
        return which::head(ui, view, page, (left, bar.right() - AIR, middle), orders);
    }
    if let Some(page) = page {
        return title(ui, set, (words.say(page), None), (left, bar.right() - AIR, middle));
    }
    let mochi = view.mochi();
    let Some(thread) = view.thread() else {
        home::incognito(ui, view, pos2(bar.right() - AIR, middle), orders);
        // The page says it itself, under the sign of Boite.
        return;
    };
    if open.is_some() {
        let front = panel::front(view, ui.ctx(), sidebar.kept.panel.tabs(thread.id));
        let right = named_door(ui, set, pos2(bar.right() - AIR, middle), front);
        let name = mochi.map_or(&thread.title, |here| &here.profile.own.name);
        return title(ui, set, (name, None), (left, right - 10.0, middle));
    }
    let count = sidebar.kept.panel.tabs(thread.id).map_or(0, |tabs| tabs.surfaces.len());
    if let Some(here) = mochi {
        let name = &here.profile.own.name;
        let more = button(ui, set, "mochi menu", pos2(right, middle), (icon::MORE, &words.fill(ACTIONS_OF, name)));
        menu::about(&more, name, |ui| mochis::head::choices(ui, view, &here, orders));
        // What it does is what a person looks for there first.
        let wish = if count == 0 { Wish::Show(Surface::Desk) } else { Wish::Toggle };
        let right = panels(ui, set, (pos2(right - 24.0, middle), count), wish, orders);
        return mochis::head::narrow(ui, view, &here, sidebar, (left - 5.0, right - 8.0, middle), orders);
    }
    let name = words.fill(ACTIONS_OF, &thread.title);
    let more = button(ui, set, "what a title does", pos2(right, middle), (icon::MORE, &name));
    menu::about(&more, &thread.title, |ui| menu::conversation(ui, view, thread, Named::Title(thread.id), orders));
    let right = panels(ui, set, (pos2(right - 24.0, middle), count), Wish::Toggle, orders);
    let right = home::private(ui, view, pos2(right - 6.0, middle));
    if let Some(name) = sidebar.naming.as_mut().filter(|name| name.what == Named::Title(thread.id)) {
        let place = Rect::from_min_max(pos2(left, middle - 14.0), pos2(right, middle + 14.0));
        if name.field(ui, set, place, FontId::new(16.0, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    title(ui, set, (&thread.title, project), (left, right, middle));
}

fn title(ui: &Ui, set: &Setter, (name, under): (&str, Option<&str>), (left, right, middle): (f32, f32, f32)) {
    let theme = set.theme;
    let under = under.map(|under| set.line(under, Theme::text(Face::Text, 12.0, theme.muted), right - left));
    let size = if under.is_some() { 14.0 } else { 16.0 };
    let mut format = Theme::text(Face::Title, size, theme.foreground);
    format.line_height = Some(size * 1.2);
    let whole = under.as_ref().map_or_else(|| name.to_string(), |under| format!("{name}, {}", under.text()));
    let mut name = LayoutJob::single_section(name.into(), format);
    // A long one takes a second line before it loses its end.
    name.wrap = TextWrapping { max_rows: 2, ..TextWrapping::wrap_at_width(right - left) };
    let name = set.job(name);
    let tall = name.size().y + under.as_ref().map_or(0.0, |under| under.size().y);
    let mut top = middle - tall / 2.0;
    says(ui, "page", Rect::from_min_max(pos2(left, top), pos2(right, top + tall)), &whole);
    for said in [Some(name), under].into_iter().flatten() {
        let next = top + said.size().y;
        ui.painter().galley(pos2(left, top), said, theme.foreground);
        top = next;
    }
}

/// What names the panel that is open: the list of them all opens under it.
pub fn door() -> Id {
    Id::unique("panel")
}

/// Its sign and its name, or what they all are while there is none. Says where it begins.
fn named_door(ui: &Ui, set: &Setter, right: egui::Pos2, front: Option<(char, String)>) -> f32 {
    let theme = set.theme;
    let (mark, name) = front.unwrap_or_else(|| (icon::PANEL_RIGHT, set.words.say(PANELS).into()));
    let word = set.line(&*name, Theme::text(Face::Medium, TEXT_META, theme.foreground), 110.0);
    let place = Rect::from_min_max(right - vec2(word.size().x + 66.0, 18.0), right + vec2(0.0, 18.0));
    let pressed = press(ui, door(), place, &name, Look::Outline, theme);
    // It is held down for as long as a panel is open.
    ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(true));
    let (mark, chevron) = (set.icon(mark, 16.0, theme.foreground), set.icon(icon::CHEVRON_DOWN, 12.0, theme.muted));
    let left = place.left_center();
    ui.painter().galley(left + vec2(12.0, -mark.size().y / 2.0), mark, theme.foreground);
    let after = left.x + 34.0 + word.size().x + 8.0;
    ui.painter().galley(left + vec2(34.0, -word.size().y / 2.0), word, theme.foreground);
    ui.painter().galley(pos2(after, left.y - chevron.size().y / 2.0), chevron, theme.muted);
    place.left()
}

/// What opens the panel, with how many are in it.
fn panels(ui: &Ui, set: &Setter, (right, count): (egui::Pos2, usize), wish: Wish, orders: &mut Vec<Order>) -> f32 {
    let (theme, name) = (set.theme, set.words.say(PANELS));
    let ink = theme.muted;
    let word = set.line(name, Theme::text(Face::Medium, 13.0, ink), f32::INFINITY);
    let count =
        (count > 0).then(|| set.line(count.to_string(), Theme::text(Face::Medium, 13.0, theme.foreground), 40.0));
    let badge = count.as_ref().map_or(0.0, |count| (count.size().x + 10.0).max(18.0));
    let after = if badge > 0.0 { badge + 8.0 } else { 0.0 };
    let place = Rect::from_min_max(right - vec2(word.size().x + 20.0 + after, 17.0), right + vec2(0.0, 17.0));
    let pressed = press(ui, door(), place, name, Look::Outline, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(false));
    ui.painter().galley(pos2(place.left() + 10.0, place.center().y - word.size().y / 2.0), word, ink);
    if let Some(count) = count {
        let round = Rect::from_center_size(pos2(place.right() - 10.0 - badge / 2.0, right.y), vec2(badge, 18.0));
        ui.painter().rect_filled(round, 9, theme.surface_3);
        ui.painter().galley(round.center() - count.size() / 2.0, count, theme.foreground);
    }
    if pressed.clicked() {
        orders.push(Order::Panel(wish));
    }
    place.left()
}

/// The foot, where a thumb rests: the lists, with what waits for the person and what is at work in each.
pub fn foot(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, orders: &mut Vec<Order>) {
    if foot_tall() == 0.0 {
        return;
    }
    let tally = &sidebar.tally(ui, view);
    let on = if sidebar.is_away(view.machines) { Place::Activity } else { sidebar.place().unwrap_or_default() };
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let all = ui.max_rect().with_min_y(ui.max_rect().bottom() - FOOT);
    ui.painter().hline(all.x_range(), all.top() + 0.5, Theme::hairline(theme.border));
    let places: Vec<_> = Place::ALL.iter().filter(|(place, ..)| *place != Place::Mochis || tally.has_mochis).collect();
    let wide = (all.width() - 8.0) / places.len() as f32;
    for (nth, (place, sign, name)) in places.into_iter().enumerate() {
        let cell = Rect::from_min_size(all.min + vec2(4.0 + wide * nth as f32, 7.0), vec2(wide, 54.0));
        let (count, told) = match place {
            Place::Conversations => (tally.works, tally.at_work(words)),
            Place::Activity if tally.needs > 0 => (tally.needs, tally.waits(words)),
            _ => (0, None),
        };
        let name = words.say(*name);
        let full = told.map_or_else(|| name.into(), |told| format!("{name}, {told}"));
        let pressed = press(ui, Id::unique(("place", *place)), cell, &full, Look::Drawn, theme);
        let is_on = *place == on;
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_selected(is_on));
        let glyph = Rect::from_center_size(pos2(cell.center().x, cell.top() + 17.0), vec2(48.0, 30.0));
        if is_on || pressed.is_pointer_button_down_on() {
            let ground = if is_on { theme.surface_3 } else { theme.hover };
            ui.painter().rect_filled(glyph, 15.0, ground);
        }
        let ink = if is_on { theme.foreground } else { theme.muted };
        let sign = set.icon(*sign, 20.0, ink);
        ui.painter().galley(glyph.center() - sign.size() / 2.0, sign, ink);
        let name = set.line(name, Theme::text(Face::Medium, 13.0, ink), wide);
        ui.painter().galley(pos2(cell.center().x - name.size().x / 2.0, glyph.bottom() + 2.0), name, ink);
        let ground = if is_on { theme.surface_3 } else { theme.background };
        let dot = |ink: Color32| {
            let at = glyph.center() + vec2(12.0, -10.0);
            ui.painter().circle_filled(at, 6.0, theme.background);
            ui.painter().circle_filled(at, 4.0, ink);
        };
        match place {
            _ if count > 0 => {
                let ink = if *place == Place::Activity { theme.live } else { theme.accent_text };
                let said = set.line(foot::few(count), Theme::text(Face::Title, 11.0, ink), 40.0);
                let size = vec2((said.size().x + 8.0).max(18.0), 18.0);
                let badge = Rect::from_min_size(glyph.center() + vec2(5.0, -18.0), size);
                ui.painter().rect(badge, 9.0, theme.background, Theme::hairline(ground), StrokeKind::Inside);
                ui.painter().galley(badge.center() - said.size() / 2.0, said, ink);
            }
            Place::Activity if tally.has_news => dot(theme.accent),
            Place::Mochis if tally.mochis > 0 => dot(if tally.mochis_wait { theme.live } else { theme.muted }),
            Place::Limits => match limits::worst(view.store) {
                Some(Tone::End) => dot(theme.danger),
                Some(Tone::Low) => dot(theme.low),
                _ => {}
            },
            _ => {}
        }
        if pressed.clicked() {
            sidebar.goes(*place);
            if *place == Place::Activity && view.shown != Shown::Activity {
                orders.push(Order::Show(Shown::Activity));
            }
        }
    }
}
