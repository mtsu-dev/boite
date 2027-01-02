//! What the ring says in numbers: how full it is and of what, how much was said, how long it is remembered, and the way
//! to make room.

use super::{
    cache::{Cache, State, span},
    limit, measured,
    shape::Seen,
    unread, window,
};
use crate::{
    app::{Order, View},
    menu, phone,
    sheet::{Look, Setter, press},
    texts::{INPUT, OUTPUT, TOKENS, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    capabilities,
    threads::{CacheSource, Compact, CompactParams, Context, Stats, Thread, ThreadParams, ThreadStatus},
};
use egui::{Color32, CornerRadius, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const CONTEXT: Text = Text("Context", "Contexte");
const ABOUT: Text = Text("About the measurement", "À propos de la mesure");
const COMPACT: Text = Text("Compact context", "Compacter le contexte");
const BUSY: Text = Text("Wait for the current turn to finish", "Attendez la fin du tour en cours");
const NO_SESSION: Text = Text("Send a message before compacting", "Envoyez un message avant de compacter");
const CANNOT: Text =
    Text("This agent has not advertised context compaction", "Cet agent n'a pas annoncé de compactage du contexte");
pub(super) const SEES: Text = Text("What the agent sees", "Ce que voit l'agent");
const USED: Text = Text("{}% used", "{}\u{a0}% utilisé");
const FREE: Text = Text("{} tokens available", "{} jetons disponibles");
const OVER: Text = Text("{} tokens over the limit", "{} jetons au-delà de la limite");
const BEFORE: Text = Text("{} tokens before auto-compaction", "{} jetons avant compaction automatique");
const PAST: Text =
    Text("{} tokens past the auto-compaction threshold", "{} jetons au-delà du seuil de compaction automatique");
const ENDS: Text = Text("Auto-compaction threshold.", "Seuil de compaction automatique.");
const ENDS_BEFORE: Text = Text(
    "Auto-compaction threshold. The model supports {} tokens.",
    "Seuil de compaction automatique. Le modèle accepte {} jetons.",
);
const NO_PARTS: Text = Text("This agent does not report a breakdown.", "Cet agent ne détaille pas sa consommation.");
const CACHED: Text = Text("Cached input", "Entrée en cache");
const MEASURED: Text = Text("Last measurement", "Dernière mesure");
const COMPACTIONS: Text = Text("Compactions", "Compactions");
const PROMPTS: Text = Text("Messages sent", "Messages envoyés");
const HINT: Text = Text(
    "The agent swaps the conversation so far for a summary, which frees context. Every message stays readable here.",
    "L'agent remplace la conversation jusqu'ici par un résumé, ce qui libère du contexte. Chaque message reste lisible ici.",
);
const CACHE: Text = Text("Prompt cache", "Cache de prompt");
const LEFT: Text = Text("{} left", "encore {}");
const MAYBE: Text = Text("maybe · {}", "peut-être · {}");
const COLD: Text = Text("cold", "froid");
const LIFETIME: Text = Text("Cache lifetime", "Durée de vie du cache");
const DOCUMENTED: Text = Text("docs", "doc");
const READ: Text = Text("Read last turn", "Lu au dernier tour");
const FORGOTTEN: Text = Text(
    "The provider no longer keeps this conversation: the next message pays its full input again.",
    "Le fournisseur ne garde plus cette conversation : le prochain message paie à nouveau toute son entrée.",
);
const MISSED: Text = Text(
    "The last turn read nothing from the cache and paid its full input. If this repeats, the provider or the gateway does not reuse this conversation's cache.",
    "Le dernier tour n'a rien lu dans le cache et a payé toute son entrée. Si cela se répète, le fournisseur ou la passerelle ne réutilise pas le cache de cette conversation.",
);
const SWITCHED: Text = Text("Model or account changed.", "Modèle ou compte changé.");

/// The one agent that notes what it was given.
const NOTES: &str = "claude";
const WIDE: f32 = 288.0;

/// Whether the measurement is unfolded.
fn unfolded() -> Id {
    Id::unique("context measurement")
}

/// Which state of the conversation was asked about.
fn asked() -> Id {
    Id::unique("context asked")
}

pub(super) fn closed(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<bool>(unfolded());
        data.remove::<String>(asked());
    });
}

/// Asks what the card says, when it opens and each time something ends.
fn ask(ui: &Ui, thread: &Thread, orders: &mut Vec<Order>) {
    let state = format!("{} {:?} {}", thread.id, thread.status, thread.selection_version);
    if ui.data(|data| data.get_temp::<String>(asked())).as_ref() != Some(&state) {
        ui.data_mut(|data| data.insert_temp(asked(), state));
        let params = ThreadParams { thread_id: thread.id };
        orders.push(Order::learn::<Stats>(params));
        orders.push(Order::learn::<capabilities::Get>(params));
    }
}

pub(super) fn show(
    ui: &mut Ui,
    view: &View,
    thread: &Thread,
    cache: Option<Cache>,
    seen: &mut Option<Seen>,
    orders: &mut Vec<Order>,
) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    ask(ui, thread, orders);
    ui.set_width(menu::wide(ui, WIDE));
    ui.spacing_mut().item_spacing.y = 0.0;
    let read = measured(thread);
    let ends = read.and_then(|read| limit(view, thread, read));
    let used = read.zip(ends).map(|(read, ends)| read.tokens as f32 / ends as f32);
    let percent = used.map(|used| words.fill(USED, (used.min(1.0) * 100.0).round())).unwrap_or_default();
    let head = pair(
        ui,
        set,
        (words.say(CONTEXT), Face::Title, TEXT_BODY, theme.foreground),
        (&percent, Face::Title, TEXT_BODY, theme.foreground),
    );
    if let Some(read) = read {
        let name = set.line(words.say(CONTEXT), Theme::text(Face::Title, TEXT_BODY, theme.foreground), WIDE);
        let at = pos2(head.left() + name.size().x + 17.0, head.center().y);
        let open = ui.data(|data| data.get_temp::<bool>(unfolded())).unwrap_or_default();
        let button = menu::small(ui, set, Id::unique("about the context"), at, icon::INFO, words.say(ABOUT));
        ui.ctx().accesskit_node_builder(button.id, |node| node.set_expanded(open));
        if button.clicked() {
            ui.data_mut(|data| data.insert_temp(unfolded(), !open));
        }
        ui.add_space(8.0);
        numbers(ui, view, read, ends);
        if open {
            measurement(ui, view, read, ends);
        }
    } else {
        ui.add_space(8.0);
        line(ui, set, words.say(unread(thread)), theme.muted);
    }
    let stats = view.store.facts.known::<Stats>().filter(|stats| stats.thread_id == thread.id);
    if let Some(stats) = stats {
        rule(ui, set);
        for (name, number) in [(COMPACTIONS, stats.compactions), (PROMPTS, stats.prompts)] {
            fact(ui, set, words.say(name), &words.grouped(number.into()));
        }
    }
    ui.add_space(10.0);
    compact(ui, view, thread, orders);
    if thread.provider_id == NOTES {
        ui.add_space(10.0);
        if button(ui, set, (icon::SCAN_EYE, words.say(SEES)), true) {
            *seen = Some(Seen::of(thread.id, orders));
            ui.close();
        }
    }
    if let Some(cache) = cache {
        remembered(ui, view, cache, stats.is_some_and(|stats| stats.prompts > 1));
    }
}

/// How full it is, as a count, a bar of what fills it, and what is left.
fn numbers(ui: &mut Ui, view: &View, read: &Context, ends: Option<u64>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let of = ends.map(|ends| format!(" / {}", words.grouped(ends))).unwrap_or_default();
    line(ui, set, &format!("{}{of} {}", words.grouped(read.tokens), words.say(TOKENS)), theme.foreground);
    ui.add_space(8.0);
    let bar = ui.allocate_response(vec2(ui.available_width(), 7.0), Sense::hover()).rect;
    ui.painter().rect_filled(bar, 3, theme.active);
    let whole = ends.unwrap_or(read.tokens).max(1) as f32;
    // The first part and what ends the bar are round as the bar is.
    let mut from = bar.left();
    for (_, count, ink) in parts(read, theme) {
        let to = (from + bar.width() * count as f32 / whole).min(bar.right());
        let round = |on: bool| if on { 3 } else { 0 };
        let (west, east) = (round(from <= bar.left()), round(to >= bar.right()));
        let corners = CornerRadius { nw: west, sw: west, ne: east, se: east };
        ui.painter().rect_filled(Rect::from_x_y_ranges(from..=to, bar.y_range()), corners, ink);
        from = to;
    }
    let Some(ends) = ends else { return };
    ui.add_space(8.0);
    let by_itself = window(read).is_none_or(|window| ends < window);
    let left = match (read.tokens > ends, by_itself) {
        (true, true) => PAST,
        (true, false) => OVER,
        (false, true) => BEFORE,
        (false, false) => FREE,
    };
    line(ui, set, &words.fill(left, words.grouped(read.tokens.abs_diff(ends))), theme.muted);
}

/// What it is made of, for an agent that says so.
fn parts(read: &Context, theme: &Theme) -> Vec<(Text, u64, Color32)> {
    let Some(parts) = read.breakdown else {
        return vec![(TOKENS, read.tokens, theme.subtle)];
    };
    vec![
        (INPUT, parts.input, theme.subtle),
        (CACHED, parts.cache, theme.success),
        (OUTPUT, parts.output, theme.wave_edit),
    ]
}

/// Why it ends there, the count of each part, and when that was.
fn measurement(ui: &mut Ui, view: &View, read: &Context, ends: Option<u64>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    rule(ui, set);
    match window(read) {
        Some(window) if ends.is_some_and(|ends| ends < window) => {
            line(ui, set, &words.fill(ENDS_BEFORE, words.grouped(window)), theme.muted);
            ui.add_space(8.0);
        }
        None if ends.is_some() => {
            line(ui, set, words.say(ENDS), theme.muted);
            ui.add_space(8.0);
        }
        _ => {}
    }
    if read.breakdown.is_some() {
        for (name, count, ink) in parts(read, theme) {
            let place = fact(ui, set, &format!("    {}", words.say(name)), &words.grouped(count));
            let dot = Rect::from_center_size(pos2(place.left() + 4.0, place.center().y), vec2(7.0, 7.0));
            ui.painter().rect_filled(dot, 2, ink);
        }
    } else {
        line(ui, set, words.say(NO_PARTS), theme.muted);
        ui.add_space(8.0);
    }
    fact(ui, set, words.say(MEASURED), &words.clock(read.at));
}

fn compact(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let can = view.store.facts.of::<capabilities::Get>();
    let can = can.filter(|can| can.as_ref().map_or(true, |can| can.thread_id == thread.id));
    let why = match can {
        _ if matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting) => {
            Some(BUSY)
        }
        _ if thread.session_id.is_none() => Some(NO_SESSION),
        Some(Ok(can)) if can.compaction.available => None,
        Some(_) => Some(CANNOT),
        // It is asked at this moment.
        None => None,
    };
    if button(ui, set, (icon::SHRINK, words.say(COMPACT)), why.is_none()) {
        orders.push(Order::tell::<Compact>(CompactParams { thread_id: thread.id, expected_selection_version: None }));
        ui.close();
    }
    ui.add_space(8.0);
    line(ui, set, words.say(why.unwrap_or(HINT)), set.theme.muted);
}

/// How long the provider remembers it, and what that means for the next message. The first turn has nothing to read from
/// it: `had_some` once there was another.
fn remembered(ui: &mut Ui, view: &View, cache: Cache, had_some: bool) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    rule(ui, set);
    let ink = match cache.state {
        State::Warm(_) => theme.success,
        _ => cache.ink(theme),
    };
    let state = match cache.state {
        State::Warm(left) => words.fill(LEFT, span(left)),
        State::Maybe(left) => words.fill(MAYBE, span(left)),
        State::Cold | State::Switched => words.say(COLD).into(),
    };
    cache.wake(ui.ctx());
    pair(ui, set, (words.say(CACHE), Face::Title, TEXT_META, theme.foreground), (&state, Face::Text, TEXT_META, ink));
    ui.add_space(8.0);
    let lasts = span(cache.kept.ttl_seconds.into());
    let lasts = match (cache.kept.max_seconds, cache.kept.source) {
        (Some(most), _) => {
            words.either(format!("{lasts} to {}", span(most.into())), format!("{lasts} à {}", span(most.into())))
        }
        (None, CacheSource::Reported) => format!("{lasts} · API"),
        (None, CacheSource::Documented) => format!("{lasts} · {}", words.say(DOCUMENTED)),
    };
    fact(ui, set, words.say(LIFETIME), &lasts);
    fact(ui, set, words.say(READ), &words.grouped(cache.kept.read_tokens));
    match cache.state {
        State::Cold => line(ui, set, words.say(FORGOTTEN), theme.muted),
        State::Switched => line(ui, set, words.say(SWITCHED), theme.muted),
        State::Warm(_) | State::Maybe(_) if had_some && cache.kept.read_tokens == 0 => {
            line(ui, set, words.say(MISSED), theme.muted);
        }
        State::Warm(_) | State::Maybe(_) => {}
    }
}

/// A button as wide as the card. Says whether it was pressed.
fn button(ui: &mut Ui, set: &Setter, (mark, name): (char, &str), on: bool) -> bool {
    let theme = set.theme;
    let shown = ui.add_enabled_ui(on, |ui| {
        let place = ui
            .allocate_response(
                vec2(ui.available_width(), if phone::is_on(ui.ctx()) { 44.0 } else { 32.0 }),
                Sense::hover(),
            )
            .rect;
        let pressed = press(ui, Id::unique(("context", name)), place, name, Look::Outline, theme);
        let ink = if on { theme.foreground } else { theme.faint };
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, ink), WIDE);
        let mark = set.icon(mark, 14.0, ink);
        let left = place.center().x - (name.size().x + 22.0) / 2.0;
        ui.painter().galley(pos2(left, place.center().y - mark.size().y / 2.0), mark, ink);
        ui.painter().galley(pos2(left + 22.0, place.center().y - name.size().y / 2.0), name, ink);
        pressed.clicked()
    });
    shown.inner
}

pub(super) fn line(ui: &mut Ui, set: &Setter, text: &str, ink: Color32) {
    let said = set.text(text, Theme::text(Face::Text, TEXT_META, ink), ui.available_width());
    let place = ui.allocate_response(vec2(ui.available_width(), said.size().y), Sense::hover());
    place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(place.rect.min, said, ink);
}

pub(super) fn fact(ui: &mut Ui, set: &Setter, name: &str, value: &str) -> Rect {
    let place = pair(
        ui,
        set,
        (name, Face::Text, TEXT_META, set.theme.muted),
        (value, Face::Text, TEXT_META, set.theme.foreground),
    );
    ui.add_space(6.0);
    place
}

/// Words, and how they are written.
type Told<'a> = (&'a str, Face, f32, Color32);

/// A name, and what it comes to at the other end of the line.
fn pair(ui: &mut Ui, set: &Setter, (said, face, size, ink): Told, (end, end_face, end_size, end_ink): Told) -> Rect {
    let wide = ui.available_width();
    let name = set.line(said, Theme::text(face, size, ink), wide);
    let value = set.line(end, Theme::text(end_face, end_size, end_ink), wide);
    let told = ui.allocate_response(vec2(wide, name.size().y), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{} {end}", said.trim_start())));
    let place = told.rect;
    ui.painter().galley(place.min, name, ink);
    ui.painter().galley(place.right_center() - vec2(value.size().x, value.size().y / 2.0), value, end_ink);
    place
}

pub(super) fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(ui.available_width(), 25.0), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.center().y, Theme::hairline(set.theme.border));
}
