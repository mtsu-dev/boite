//! The machines in the list: the button that shows them and picks one, and what says which of them something is on.

use super::Sidebar;
use crate::{
    app::{HOME, Order, Reached, Seat, View},
    cut,
    desk::Wish,
    menu,
    pages::{OURS, Page, machines::MACHINES},
    sheet::{Look, press},
    texts::{ALL_MACHINES, CONNECTED, RECONNECT, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    vault,
};
use egui::{Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

const CONNECTING: Text = Text("Connecting", "Connexion");
pub const OFFLINE: Text = Text("Offline", "Hors ligne");
const REFUSED: Text = Text("Access lost", "Accès perdu");
const APART: Text = Text("Version too far apart", "Version trop éloignée");
const MANAGE: Text = Text("Manage machines", "Gérer les machines");
pub const AGAIN: Text = Text("Add again", "Rajouter");
/// Of a line of the menu, and of the name of the one that is picked.
const WIDE: f32 = 260.0;
const TALL: f32 = 34.0;

impl Reached {
    pub const fn word(self) -> Text {
        match self {
            Self::Ready => CONNECTED,
            Self::Connecting => CONNECTING,
            Self::Offline => OFFLINE,
            Self::Refused => REFUSED,
            Self::Apart => APART,
        }
    }

    /// What a person can do about it.
    pub const fn remedy(self) -> Option<Text> {
        match self {
            Self::Offline => Some(RECONNECT),
            Self::Refused => Some(AGAIN),
            // A phone may go to another machine from there.
            Self::Apart if cfg!(target_os = "android") => Some(RECONNECT),
            Self::Ready | Self::Connecting | Self::Apart => None,
        }
    }
}

/// Tries it again, as a new one when it turned this computer away.
pub fn again(seat: Seat) -> Order {
    Order::Desk(Wish::Reconnect).on(seat)
}

/// How it is reached: full when it answers, amber when it waits for the person.
pub fn dot(ui: &Ui, theme: &Theme, center: Pos2, reached: Reached) {
    match reached {
        Reached::Ready => ui.painter().circle_filled(center, 3.5, theme.success),
        Reached::Refused => ui.painter().circle_filled(center, 3.5, theme.live),
        _ => ui.painter().circle_stroke(center, 2.75, Stroke::new(1.5, theme.muted)),
    };
}

impl Sidebar {
    /// The button at the foot of the list, once there are several. It ends at `right`; says where it begins.
    pub(crate) fn pick(&mut self, ui: &Ui, view: &View, right: Pos2, orders: &mut Vec<Order>) -> f32 {
        if !view.machines.is_several() {
            return right.x;
        }
        let (set, theme, words, all) = (view.set, view.set.theme, view.set.words, view.machines);
        let one = self.only(view);
        let place = Rect::from_min_max(right - vec2(32.0, 16.0), right + vec2(0.0, 16.0));
        let states = all.all().into_iter().map(|(seat, _)| (seat, all.reached(seat))).collect::<Vec<_>>();
        let said = states.iter().map(|(seat, reached)| format!("{}: {}", all.name(*seat), words.say(reached.word())));
        let said = [words.say(MACHINES).to_string()].into_iter().chain(said).collect::<Vec<_>>().join("\n");
        if one.is_some() {
            ui.painter().rect(place, RADIUS_MD, theme.active, Theme::hairline(theme.edge), StrokeKind::Inside);
        }
        let pressed = press(ui, Id::unique("machines"), place, words.say(MACHINES), Look::Bare, theme);
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*said));
        let pressed = pressed.on_hover_text(said);
        let center = pos2(place.left() + 16.0, place.center().y);
        let ink = if one.is_some() { theme.foreground } else { crate::sheet::ink(ui, &pressed, theme) };
        let mark = set.icon(icon::MONITOR, 17.0, ink);
        ui.painter().galley(center - mark.size() / 2.0, mark, ink);
        // One that waits for the person is told first, then one that is away.
        let is = |what: Reached| states.iter().any(|(_, reached)| *reached == what);
        let away = states.iter().map(|(_, reached)| *reached).find(|reached| *reached != Reached::Ready);
        let worst = if is(Reached::Refused) { Reached::Refused } else { away.unwrap_or(Reached::Ready) };
        let at = center + vec2(8.5, 2.5);
        ui.painter().circle_filled(at, 5.5, if pressed.hovered() { theme.hover } else { theme.frame });
        dot(ui, theme, at, worst);
        menu::under(&pressed, |ui| {
            menu::head(ui, set, words.say(MACHINES));
            if menu::choice(ui, set, one.is_none(), words.say(ALL_MACHINES), None) {
                self.machine = None;
            }
            for (seat, reached) in states {
                if line(ui, view, (seat, reached), one == Some(seat), orders) {
                    self.machine = Some(seat);
                    let has = |id| all.store(seat).is_some_and(|store| store.project(id).is_some());
                    self.kept.display.only.take_if(|id| !has(*id));
                }
            }
            menu::rule(ui, set);
            if menu::item(ui, set, icon::GEAR, words.say(MANAGE)) {
                orders.push(Order::Setting(Page::Machines, None));
            }
        });
        place.left()
    }
}

/// A machine of the menu: whether it is picked, how it is reached, and what can be done about that. Says whether it was
/// pressed.
fn line(ui: &mut Ui, view: &View, (seat, reached): (Seat, Reached), on: bool, orders: &mut Vec<Order>) -> bool {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let mut place = ui.allocate_response(vec2(WIDE.max(ui.available_width()), TALL), Sense::hover()).rect;
    let (name, state) = (view.machines.name(seat), words.say(reached.word()));
    let name = if seat == HOME { format!("{name} ({})", words.say(OURS)) } else { name.into() };
    let id = Id::unique(("machine", seat));
    if let Some(remedy) = reached.remedy().filter(|_| seat != HOME || vault::OWN.is_some()) {
        let at = pos2(place.right() - 17.0, place.center().y);
        let said = format!("{}: {name}", words.say(remedy));
        if menu::small(ui, set, id.with("again"), at, icon::REFRESH, &said).clicked() {
            orders.push(again(seat));
        }
        place.max.x -= 34.0;
    }
    let pressed = press(ui, id, place, &name, Look::Bare, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("{name}: {state}")));
    let middle = place.center().y;
    if on {
        let mark = set.icon(icon::CHECK, 16.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 18.0, middle) - mark.size() / 2.0, mark, theme.muted);
    }
    dot(ui, theme, pos2(place.left() + 40.0, middle), reached);
    let ink = if reached == Reached::Refused { theme.live } else { theme.subtle };
    let state = set.line(state, Theme::text(Face::Text, TEXT_META, ink), 200.0);
    let right = place.right() - 10.0 - state.size().x;
    ui.painter().galley(pos2(right, middle - state.size().y / 2.0), state, ink);
    let name = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), f32::INFINITY);
    let room = Rect::from_min_max(pos2(place.left() + 52.0, place.top()), pos2(right - 10.0, place.bottom()));
    cut::line(ui, name, room);
    pressed.clicked()
}

/// The first line of a project whose machine is away: why it is, and what can be done about it.
pub(super) fn away(ui: &Ui, view: &View, id: Id, place: Rect, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (reached, middle) = (view.machines.reached(view.seat), place.top() + 13.0);
    let said = view.store.away.say(words, view.machines.name(view.seat));
    dot(ui, theme, pos2(place.left() + 33.5, middle), reached);
    let mut right = place.right() - 8.0;
    if let Some(remedy) = reached.remedy() {
        let does = |ink| set.line(words.say(remedy), Theme::text(Face::Medium, TEXT_META, ink), 140.0);
        let wide = does(theme.muted).size().x + 35.0;
        let button = Rect::from_min_size(pos2(right - wide, middle - 13.0), vec2(wide, 26.0));
        let name = format!("{}: {}", words.say(remedy), view.machines.name(view.seat));
        let pressed = press(ui, id.with("again"), button, &name, Look::Outline, theme);
        if pressed.clicked() {
            orders.push(again(view.seat));
        }
        let (does, sign) = (does(theme.foreground), set.icon(icon::REFRESH, 13.0, theme.foreground));
        ui.painter().galley(pos2(button.left() + 8.0, middle - sign.size().y / 2.0), sign, theme.foreground);
        ui.painter().galley(pos2(button.left() + 27.0, middle - does.size().y / 2.0), does, theme.foreground);
        right = button.left() - 8.0;
    }
    let room = Rect::from_min_max(pos2(place.left() + 45.0, middle - 13.0), pos2(right, middle + 13.0));
    let line = set.line(&*said, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    cut::line(ui, line, room);
    let heard = ui.interact(room, id, Sense::hover());
    heard.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    heard.on_hover_text(said);
}
