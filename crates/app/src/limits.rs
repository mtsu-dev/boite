//! What is left of each subscription: as a share at the foot of the list, and in the popup that it opens.

pub mod moves;

use crate::{
    app::{Order, Shown, View},
    choices,
    habits::Control,
    logo, menu,
    pages::Page,
    popover::{Popover, meter, tag},
    sheet::{Look, Setter, press},
    store::Store,
    texts::{CONNECT_PROVIDER, LEFT, Text},
    theme::{Face, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    times::local,
    words::Words,
};
use api::{
    AccountId, Time,
    accounts::{Quota, QuotaStatus, Quotas, QuotasParams, Window},
};
use chrono::Datelike;
use egui::{Color32, Id, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

const WIDE: f32 = 340.0;
/// What is left in the window that speaks for an account.
const TEXT_LEAD: f32 = 20.0;
pub const TITLE: Text = Text("Account limits", "Limites des comptes");
pub const AGAIN: Text = Text("Refresh quotas", "Actualiser les quotas");
const PAGE: Text = Text("Limits page", "Page des limites");
pub const EMPTY: Text = Text(
    "Connect a provider to see its subscription limits.",
    "Connectez un fournisseur pour voir ses limites d'abonnement.",
);
const HERE: Text = Text("This conversation", "Cette conversation");
const NOTHING: Text = Text("Unavailable", "Indisponible");
pub const STALE: Text = Text("Last successful reading", "Dernière lecture réussie");
pub const OPENS: Text = Text("Resets {}", "Repart {}");
pub const NO_RESET: Text = Text("Reset time not reported", "Heure de réinitialisation non communiquée");
const HOURS: Text = Text("{} hours", "{} heures");

/// How much is left of a hundred, to the tenth.
pub fn left(window: &Window) -> f64 {
    ((100.0 - window.used_percent).clamp(0.0, 100.0) * 10.0).round() / 10.0
}

impl Words {
    /// A share, with the comma of the language and no zero after it.
    pub fn share(&self, share: f64) -> String {
        let said = format!("{}", (share * 10.0).round() / 10.0);
        if self.french { said.replace('.', ",") } else { said }
    }

    /// A window by its name: the core says it in English, with that of a model before it for some.
    pub fn window(&self, label: &str) -> String {
        let one = |part: &str| match part {
            "Weekly" => self.either("Weekly".into(), "Semaine".into()),
            "Monthly" => self.either("Monthly".into(), "Mensuelle".into()),
            "Credits" => self.either("Credits".into(), "Crédits".into()),
            _ => match part.strip_suffix(" hours").or(part.strip_suffix('h')).map(str::parse::<f64>) {
                Some(Ok(hours)) => self.fill(HOURS, self.share(hours)),
                _ => part.into(),
            },
        };
        label.split(" · ").map(one).collect::<Vec<_>>().join(" · ")
    }

    /// When a window opens again: the day while it is of this week, the date after that.
    pub fn opens(&self, at: Time) -> String {
        let (then, days) = (local(at), (at.0 - Time::now().0) / 86_400_000);
        if (0..6).contains(&days) || then.date_naive() == local(Time::now()).date_naive() {
            return self.moment(at);
        }
        let time = self.time(&then);
        self.either(
            format!("{} {}, {time}", then.format("%b"), then.day()),
            format!("{:02}/{:02} {time}", then.day(), then.month()),
        )
    }
}

/// The accounts that say what is left of them, in the order the person gave them.
pub fn shown(store: &Store) -> Vec<&Quota> {
    let order = store.settings.get("quotaOrder").and_then(|order| order.as_array());
    let place = |quota: &Quota| order.and_then(|all| all.iter().position(|id| id.as_str() == Some(&quota.account_id)));
    let on = |quota: &&Quota| {
        quota.enabled
            && matches!(quota.status, QuotaStatus::Ready | QuotaStatus::Unavailable)
            && store.provider(&quota.provider_id).is_none_or(|provider| provider.enabled)
    };
    let mut shown: Vec<_> = store.facts.known::<Quotas>().into_iter().flatten().filter(on).collect();
    shown.sort_by_key(|quota| place(quota).unwrap_or(usize::MAX));
    shown
}

/// The window that speaks for an account: the one its gateway chose, that of the week, or the first.
pub fn first(quota: &Quota) -> Option<&Window> {
    let of_the_week = |window: &&Window| {
        let id = window.id.to_lowercase();
        let model = id.starts_with("model:") || ["seven_day_", "seven-day-"].iter().any(|start| id.starts_with(start));
        !model && (id.contains("seven") || format!("{id} {}", window.label.to_lowercase()).contains("week"))
    };
    let windows = &quota.limits.windows;
    windows.iter().find(|window| window.primary == Some(true)).or(windows.iter().find(of_the_week)).or(windows.first())
}

/// The account that the next prompt runs on.
fn used(view: &View) -> Option<AccountId> {
    match view.shown {
        Shown::Thread(thread) => Some(view.store.thread(thread)?.account_id),
        _ => Some(choices::first(view.store)?.account_id),
    }
}

/// Green while there is enough, and red once there is none. What is low is read in the ink of the text.
fn ink(theme: &Theme, window: &Window) -> Color32 {
    match window.used_percent {
        100.0.. => theme.danger,
        80.0.. => theme.foreground,
        _ => theme.success,
    }
}

/// The gauge at the foot of the list, whose right end is there. Gives where it begins.
pub fn gauge(ui: &Ui, view: &View, right: egui::Pos2, orders: &mut Vec<Order>) -> f32 {
    if !view.store.shows(Control::Limits) {
        return right.x;
    }
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let account = used(view).map(|account| account.to_string());
    let shown = shown(view.store);
    let quota = shown.iter().find(|quota| Some(&quota.account_id) == account.as_ref());
    let fresh = |quota: &&&Quota| quota.status == QuotaStatus::Ready && quota.error.is_none();
    let window = quota.filter(fresh).and_then(|quota| first(quota));
    let window = window.filter(|window| window.resets_at.is_none_or(|at| at > Time::now()));
    let share = window.map(|window| {
        let share = words.either(format!("{}%", words.share(left(window))), format!("{} %", words.share(left(window))));
        set.line(share, Theme::text(Face::Title, TEXT_META, theme.muted), f32::INFINITY)
    });
    let wide = share.as_ref().map_or(32.0, |share| share.size().x + 34.0);
    let place = Rect::from_min_max(right - vec2(wide, 16.0), right + vec2(0.0, 16.0));
    let name = match (window, quota) {
        (Some(window), Some(quota)) => {
            format!(
                "{}, {}: {}",
                words.account(&quota.label),
                words.window(&window.label),
                words.fill(LEFT, words.share(left(window)))
            )
        }
        _ => words.say(TITLE).into(),
    };
    let button = press(ui, Id::unique("limits"), place, &name, Look::Bare, theme).on_hover_text(&name);
    menu::put_away(ui, view, &button, Control::Limits, orders);
    let mark = set.icon(icon::GAUGE, 17.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 7.0, right.y - mark.size().y / 2.0), mark, theme.muted);
    if let Some(share) = share {
        ui.painter().galley(pos2(place.left() + 28.0, right.y - share.size().y / 2.0), share, theme.muted);
    }
    card(view, WIDE).show(&button, view.set, orders, |ui, orders| {
        list(ui, view, &shown, (account.as_deref(), WIDE), orders);
    });
    place.left()
}

fn card(view: &View, wide: f32) -> Popover<'static> {
    let words = view.set.words;
    Popover {
        mark: icon::GAUGE,
        title: words.say(TITLE),
        wide,
        end: Some((
            icon::REFRESH,
            words.say(AGAIN),
            Order::learn::<Quotas>(QuotasParams { refresh: true, request_id: None }),
        )),
        foot: Some((words.say(PAGE), Order::Setting(Page::Limits, None))),
    }
}

/// All of it at once, in a window of this size that has nothing else.
pub fn whole_list(ui: &mut Ui, view: &View, size: Vec2, orders: &mut Vec<Order>) {
    let most = size.y - 90.0;
    card(view, size.x).fill(ui, view.set, most, orders, |ui, orders| {
        let top = ui.cursor().top();
        list(ui, view, &shown(view.store), (None, size.x), orders);
        // The way to the page stands at the foot, however few they are.
        ui.add_space((most - (ui.cursor().top() - top)).max(0.0));
    });
}

fn list(ui: &mut Ui, view: &View, shown: &[&Quota], (used, wide): (Option<&str>, f32), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if shown.is_empty() {
        // Whether there are accounts is not known before the core says so.
        let read = view.store.facts.of::<Quotas>();
        let said = match read {
            None => {
                let room = ui.allocate_exact_size(vec2(wide - 16.0, 44.0), Sense::hover()).0;
                return crate::sheet::spinner(ui, room.center(), 6.0, set.theme.accent_text);
            }
            Some(Err(reason)) => words.fill(crate::pages::limits::FAILED, reason),
            Some(Ok(_)) => words.say(EMPTY).into(),
        };
        let ink = if matches!(read, Some(Err(_))) { set.theme.danger } else { set.theme.muted };
        let said = set.text(&*said, Theme::text(Face::Text, TEXT_META, ink), wide - 24.0);
        let connects = matches!(read, Some(Ok(_)));
        let under = if connects { 68.0 } else { 24.0 };
        let room = ui.allocate_exact_size(vec2(wide - 16.0, said.size().y + under), Sense::hover());
        room.1.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.text()));
        ui.painter().galley(room.0.min + vec2(4.0, 12.0), said, ink);
        let place = Rect::from_min_size(
            room.0.left_bottom() + vec2(4.0, -42.0),
            vec2(crate::form::button_wide(set, words.say(CONNECT_PROVIDER)), 30.0),
        );
        if connects && crate::form::button(ui, set, place, ("", words.say(CONNECT_PROVIDER)), Look::Outline) {
            orders.push(Order::Setting(Page::Accounts, None));
            ui.close();
        }
    }
    let of = |(number, quota): (usize, &&Quota)| {
        account(ui, set, quota, (number > 0, used == Some(&quota.account_id)), wide)
    };
    let rows: Vec<_> = shown.iter().enumerate().map(of).collect();
    moves::rows(ui, set.theme, view.store, shown, &rows, orders);
}

/// An account, with each of its windows once it is unfolded.
fn account(ui: &mut Ui, set: &Setter, quota: &Quota, (apart, used): (bool, bool), wide: f32) -> Response {
    let (theme, words) = (set.theme, set.words);
    let id = Id::unique(("quota", &quota.account_id));
    let open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
    let windows = &quota.limits.windows;
    let main = first(quota);
    let lines = if open { 0 } else { windows.len().div_ceil(2) };
    let opens = main.and_then(|window| window.resets_at).filter(|_| !open);
    let tall = 28.0 + lines as f32 * 22.0 + if opens.is_some() || quota.error.is_some() { 20.0 } else { 0.0 };
    let room = ui.allocate_exact_size(vec2(wide - 16.0, tall.max(44.0) + 6.0), Sense::hover()).0;
    let place = room.shrink2(vec2(0.0, 2.0));
    if used {
        ui.painter().rect_filled(place, crate::theme::RADIUS_MD, theme.active);
    } else if apart {
        ui.painter().hline(room.x_range(), room.top(), Theme::hairline(theme.border));
    }
    let share = main.map(|window| words.fill(LEFT, words.share(left(window))));
    let share = share.unwrap_or_else(|| words.say(NOTHING).into());
    press(ui, id, place, &format!("{}: {share}", words.account(&quota.label)), Look::Bare, theme);
    // The whole of it is what a person drags, or moves with the arrow keys.
    let pressed = ui.interact(place, id, Sense::click_and_drag());
    let pressed = pressed.on_hover_text(words.fill(moves::REORDER, words.account(&quota.label)));
    ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(open));
    if pressed.clicked() && !windows.is_empty() {
        ui.data_mut(|data| data.insert_temp(id, !open));
    }
    head(ui, set, quota, place, share, (open, used));
    let inside = Rect::from_min_max(place.left_top() + vec2(32.0, 26.0), place.max - vec2(4.0, 0.0));
    if !open {
        small(ui, set, quota, inside);
    } else {
        windows.iter().for_each(|window| whole(ui, set, window, false));
    }
    let under = inside.min + vec2(0.0, lines as f32 * 22.0);
    let (mark, said, ink) = match (&quota.error, opens) {
        (Some(problem), _) => (icon::ALERT, words.kept(problem), theme.danger),
        (None, Some(_)) if quota.status != QuotaStatus::Ready => (icon::AGAIN, words.say(STALE).into(), theme.muted),
        (None, Some(at)) => (icon::AGAIN, words.opens(at), theme.muted),
        (None, None) => return pressed,
    };
    reset(ui, set, under, (mark, &said, ink), inside.width());
    pressed
}

/// The name of an account, and what is left of what empties first.
fn head(ui: &Ui, set: &Setter, quota: &Quota, place: Rect, share: String, (open, used): (bool, bool)) {
    let theme = set.theme;
    let middle = place.top() + 13.0;
    logo::show(ui, set, &quota.provider_id, &quota.provider_name, pos2(place.left() + 14.0, middle), 20.0);
    let chevron = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 12.0, theme.subtle);
    ui.painter().galley(pos2(place.right() - 18.0, middle - chevron.size().y / 2.0), chevron, theme.subtle);
    let share = set.line(share, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), 200.0);
    let from = place.right() - 26.0 - share.size().x;
    ui.painter().galley(pos2(from, middle - share.size().y / 2.0), share, theme.foreground);
    let start = pos2(place.left() + 32.0, middle);
    let name = set.line(
        set.words.account(&quota.label),
        Theme::text(Face::Title, TEXT_BODY, theme.foreground),
        from - start.x - 8.0,
    );
    let end = start.x + name.size().x + 8.0;
    ui.painter().galley(pos2(start.x, middle - name.size().y / 2.0), name, theme.foreground);
    if used && end + 132.0 < from {
        tag(ui, set, pos2(end, middle), set.words.say(HERE), theme.muted);
    }
}

/// The windows of an account in a few lines, two on each.
fn small(ui: &Ui, set: &Setter, quota: &Quota, inside: Rect) {
    let main = first(quota).map(|window| &window.id);
    let mut windows: Vec<_> = quota.limits.windows.iter().collect();
    windows.sort_by_key(|window| Some(&window.id) != main);
    let half = if windows.len() == 1 { inside.width() } else { (inside.width() - 12.0) / 2.0 };
    for (number, window) in windows.into_iter().enumerate() {
        let corner = inside.min + vec2((number % 2) as f32 * (half + 12.0), (number / 2) as f32 * 22.0);
        let ink = if Some(&window.id) == main { set.theme.foreground } else { set.theme.muted };
        let label = set.words.window(&window.label);
        let short = label.rsplit(" · ").next().unwrap_or(&label);
        let short = short.replace("Weekly", "Week");
        let name = set.line(short, Theme::text(Face::Text, TEXT_META, ink), 58.0);
        ui.painter().galley(corner + vec2(0.0, 11.0 - name.size().y / 2.0), name, ink);
        let track = Rect::from_min_max(corner + vec2(66.0, 7.5), corner + vec2(half, 14.5));
        bar(ui, set, track, window, &label);
    }
}

pub fn bar(ui: &Ui, set: &Setter, track: Rect, window: &Window, label: &str) {
    let share = left(window);
    let name = format!("{label}: {}", set.words.fill(LEFT, set.words.share(share)));
    meter(ui, set.theme, track, share as f32 / 100.0, ink(set.theme, window), &name);
}

/// A window with all that is known of it. The one that leads the card of its account is larger.
pub fn whole(ui: &mut Ui, set: &Setter, window: &Window, leads: bool) {
    let (theme, words) = (set.theme, set.words);
    let (size, thick, below) = if leads { (TEXT_LEAD, 10.0, 30.0) } else { (TEXT_META, 7.0, 24.0) };
    let says = leads || window.resets_at.is_some();
    let tall = below + thick + if says { 25.0 } else { 7.0 };
    let room = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover()).0;
    let inside = Rect::from_min_max(room.min + vec2(32.0, 0.0), room.max - vec2(4.0, 0.0));
    let label = words.window(&window.label);
    let ink = if window.used_percent >= 100.0 { theme.danger } else { theme.foreground };
    let share =
        set.line(words.fill(LEFT, words.share(left(window))), Theme::text(Face::Title, size, ink), f32::INFINITY);
    let name = set.line(&label, Theme::text(Face::Medium, TEXT_META, theme.foreground), inside.width() - 90.0);
    let middle = inside.top() + share.size().y / 2.0;
    ui.painter().galley(pos2(inside.left(), middle - name.size().y / 2.0), name, theme.foreground);
    ui.painter().galley(inside.right_top() - vec2(share.size().x, 0.0), share, ink);
    let track = Rect::from_min_size(inside.min + vec2(0.0, below), vec2(inside.width(), thick));
    bar(ui, set, track, window, &label);
    if says {
        let said = window.resets_at.map_or(words.say(NO_RESET).into(), |at| words.fill(OPENS, words.opens(at)));
        let at = inside.min + vec2(0.0, below + thick + 3.0);
        reset(ui, set, at, (icon::AGAIN, &said, theme.muted), inside.width());
    }
}

fn reset(ui: &Ui, set: &Setter, at: egui::Pos2, (mark, said, ink): (char, &str, Color32), wide: f32) {
    let mark = set.icon(mark, 12.0, ink);
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), wide - 17.0);
    ui.painter().galley(at + vec2(0.0, (said.size().y - mark.size().y) / 2.0), mark, ink);
    ui.painter().galley(at + vec2(17.0, 0.0), said, ink);
}
