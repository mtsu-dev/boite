//! The log as it is on this machine, the newest line first: what of it a person reads, and each line with all that it
//! holds. A copy of it is made by the core, without what is personal.

use super::{DAY, level, link, origin};
use crate::{
    app::{Order, Shown},
    facts::Mark,
    form::{CONTROL, Field, Form, hand, keep},
    live,
    sheet::Look,
    store::News,
    texts::{COPY, DURATION, SHOW_MORE, SOURCE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
    words::Words,
};
use api::{
    ThreadId, Time,
    logs::{Level, Origin, Query, Read, Record, lasted},
};
use egui::{Id, pos2, vec2};
use serde_json::Value;
use std::{cmp::Reverse, time::Duration};

pub const TITLE: Text = Text("Log", "Journal");
const LIVE: Text = Text(
    "New records appear while this page is open.",
    "Les nouvelles entrées apparaissent tant que cette page est ouverte.",
);
const SHOW: Text = Text("Show the log", "Afficher le journal");
const COPY_NAME: Text = Text("Anonymized log", "Journal anonymisé");
const EMPTY: Text = Text("No record matches these filters.", "Aucune entrée ne correspond à ces filtres.");
const END: Text = Text("Nothing older in this period.", "Rien de plus ancien sur cette période.");
const BEFORE: Text = Text("Before {}", "Avant {}");
const NEWEST: Text = Text("Newest", "Plus récentes");
const FIND: Text = Text("Search the log", "Chercher dans le journal");
const LEVEL: Text = Text("Level", "Niveau");
const LEVELS: [(Level, Text); 4] = [
    (Level::Debug, Text("Everything", "Tout")),
    (Level::Info, Text("Info and above", "Info et plus")),
    (Level::Warn, Text("Warnings and errors", "Avertissements et erreurs")),
    (Level::Error, Text("Errors only", "Erreurs seulement")),
];
const SOURCES: Text = Text("All sources", "Toutes les sources");
const THREAD: Text = Text("Conversation", "Conversation");
const THREADS: Text = Text("All conversations", "Toutes les conversations");
const PERIOD: Text = Text("Period", "Période");
const MINUTE: i64 = 60_000;
const PERIODS: [(i64, Text); 4] = [
    (15 * MINUTE, Text("Last 15 minutes", "15 dernières minutes")),
    (60 * MINUTE, Text("Last hour", "Dernière heure")),
    (24 * 60 * MINUTE, DAY),
    (7 * 24 * 60 * MINUTE, Text("Last 7 days", "7 derniers jours")),
];
/// How many lines are asked for at first and by each press, and how many the core gives at most.
const PAGE: usize = 200;
const MOST: usize = 1000;
const NAMED: usize = 40;
/// How long a person has not typed when what they look for is asked.
const PAUSE: f64 = 0.3;
const ROW: f32 = 50.0;

/// What a person reads of it.
#[derive(Clone)]
struct Hand {
    level: Level,
    origin: Option<Origin>,
    thread: Option<ThreadId>,
    period: i64,
    sought: String,
    typed: f64,
    limit: usize,
    /// Only what is older, once a person went further back than the core gives at once.
    until: Option<Time>,
    /// Under what it was asked last, and what.
    asked: Option<(Mark, Query)>,
    open: Option<String>,
}

impl Default for Hand {
    fn default() -> Self {
        let sought = String::new();
        let (level, period) = (Level::Info, 24 * 60 * MINUTE);
        Self {
            level,
            origin: None,
            thread: None,
            period,
            sought,
            typed: 0.0,
            limit: PAGE,
            until: None,
            asked: None,
            open: None,
        }
    }
}

impl Hand {
    fn query(&self) -> Query {
        let sought = self.sought.trim();
        Query {
            limit: Some(self.limit),
            thread_id: self.thread,
            min_level: Some(self.level),
            origin: self.origin,
            since: Some(Time(Time::now().0 - self.period)),
            until: self.until,
            search: (!sought.is_empty()).then(|| sought.chars().take(200).collect()),
            ..Query::default()
        }
    }

    fn ask(&mut self, orders: &mut Vec<Order>) {
        let (mark, query) = (Mark::next(), self.query());
        orders.push(Order::learn_to::<Read>(mark, query.clone()));
        self.asked = Some((mark, query));
        self.open = None;
    }
}

pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    form.about(words.say(LIVE));
    form.card(words.say(TITLE), |form| {
        if !form.folds(words.say(SHOW), "") {
            return;
        }
        let id = Id::unique("log");
        let mut mine: Hand = hand(form.ui.ctx(), form.view.store, id);
        if filters(form, &mut mine) {
            (mine.limit, mine.until) = (PAGE, None);
            mine.ask(form.orders);
        }
        if let Some((mark, query)) = mine.asked.clone() {
            lines(form, &mut mine, (mark, query));
        }
        keep(form.ui.ctx(), form.view.store, id, mine);
    });
}

/// What of it is read. Says whether something else has to be asked for.
fn filters(form: &mut Form, mine: &mut Hand) -> bool {
    let (words, store) = (form.view.set.words, form.view.store);
    let mut asks = mine.asked.is_none();
    form.more(10.0);
    let levels = LEVELS.map(|(level, name)| (level, words.say(name).to_string()));
    let origins = [Origin::Core, Origin::Shell, Origin::Ui].map(|one| (Some(one), origin(words, one).to_string()));
    let origins: Vec<_> = [(None, words.say(SOURCES).into())].into_iter().chain(origins).collect();
    let mut threads: Vec<_> = store.threads.iter().filter(|thread| !thread.archived).collect();
    threads.sort_by_key(|thread| Reverse(thread.updated_at));
    let threads = threads.into_iter().take(NAMED).map(|thread| (Some(thread.id), thread.title.clone()));
    let threads: Vec<_> = [(None, words.say(THREADS).into())].into_iter().chain(threads).collect();
    let periods = PERIODS.map(|(long, name)| (long, words.say(name).to_string()));
    form.inset(|form| {
        let mut put = |is_other: bool| asks |= is_other;
        put(form.among(words.say(LEVEL), &levels, mine.level).map(|level| mine.level = level).is_some());
        put(form.among(words.say(SOURCE), &origins, mine.origin).map(|one| mine.origin = one).is_some());
        put(form.among(words.say(THREAD), &threads, mine.thread).map(|one| mine.thread = one).is_some());
        put(form.among(words.say(PERIOD), &periods, mine.period).map(|long| mine.period = long).is_some());
    });
    let place = form.more(CONTROL + 20.0);
    let place = egui::Rect::from_min_size(place.min + vec2(0.0, 10.0), vec2(place.width(), CONTROL));
    let field = Field { hint: words.say(FIND), stays: true, ..Field::default() };
    form.write(place, words.say(FIND), "", field);
    let now = form.ui.input(|input| input.time);
    let sought = form.held(words.say(FIND)).unwrap_or_default();
    if sought != mine.sought {
        mine.sought = sought.into();
        mine.typed = now;
    }
    // A word is asked for once it is written, not letter by letter.
    let is_new = mine.asked.as_ref().is_some_and(|(_, query)| query.search != mine.query().search);
    let left = PAUSE - (now - mine.typed);
    if is_new && left > 0.0 {
        form.ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
    }
    asks || is_new && left <= 0.0
}

fn lines(form: &mut Form, mine: &mut Hand, (mark, query): (Mark, Query)) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let all = match form.view.store.facts.to::<Read>(mark) {
        None => return form.wait(),
        Some(Err(why)) => return form.note(why, theme.danger),
        Some(Ok(all)) => all,
    };
    // Nothing moves under a person who reads a line, or who went down the list.
    let is_top = form.ui.clip_rect().top() <= form.ui.cursor().top();
    if let Some(until) = mine.until
        && form.button(&words.fill(BEFORE, words.moment(until)), "", words.say(NEWEST), Look::Outline)
    {
        (mine.limit, mine.until) = (PAGE, None);
        return mine.ask(form.orders);
    }
    if is_top && mine.open.is_none() && mine.until.is_none() {
        live::look_to::<Read>(form, mark, query.clone());
    }
    if all.is_empty() {
        return form.note(words.say(EMPTY), theme.muted);
    }
    if form.button(words.say(COPY_NAME), "", words.say(COPY), Look::Outline) {
        let params = Query { anonymize: Some(true), ..query };
        form.orders.push(Order::ask::<Read>(params, |all| {
            let all: Vec<_> = all.iter().rev().map(ToString::to_string).collect();
            News::Copy(all.join("\n"))
        }));
    }
    for one in all {
        form.part(&one.id, true, |form| line(form, mine, one));
    }
    if all.len() < mine.limit {
        form.note(words.say(END), theme.subtle);
    } else if form.button(&words.grouped(all.len() as u64), "", words.say(SHOW_MORE), Look::Outline) {
        if mine.limit < MOST {
            mine.limit += PAGE;
        } else {
            (mine.limit, mine.until) = (PAGE, all.last().map(|one| one.line.at));
        }
        mine.ask(form.orders);
    }
}

/// One line of it: when, how bad and where from, over what it says. A press opens the rest.
fn line(form: &mut Form, mine: &mut Hand, one: &Record) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let is_open = mine.open.as_ref() == Some(&one.id);
    let place = form.room(ROW);
    if form.is_near(place) {
        let at = &one.line;
        let ink = if at.level == Level::Error { theme.danger } else { theme.muted };
        let took = at.duration_ms.map(|ms| format!(" · {}", lasted(ms))).unwrap_or_default();
        let (level, from) = (level(words, at.level), origin(words, one.origin));
        let head = format!("{} · {level} · {from} · {}/{}{took}", words.moment(at.at), at.source, at.event);
        let id = form.ui.scope_id().with("line");
        let whole = place.expand2(vec2(crate::form::PAD - 1.0, -1.0));
        let name = format!("{head}: {}", at.message);
        let pressed = crate::sheet::press(form.ui, id, whole, &name, Look::Bare, theme);
        form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(is_open));
        if pressed.clicked() {
            mine.open = (!is_open).then(|| one.id.clone());
        }
        let head = set.line(head, Theme::text(Face::Text, TEXT_META, ink), place.width());
        let message = at.message.lines().next().unwrap_or_default();
        let message = set.line(message, Theme::text(Face::Text, TEXT_BODY, theme.foreground), place.width());
        let top = place.center().y - (head.size().y + message.size().y) / 2.0;
        form.ui.painter().galley(pos2(place.left(), top + head.size().y), message, theme.foreground);
        form.ui.painter().galley(pos2(place.left(), top), head, ink);
    }
    if is_open {
        rest(form, words, one);
    }
}

fn rest(form: &mut Form, words: &Words, one: &Record) {
    let (at, theme) = (&one.line, form.view.set.theme);
    form.remark(&at.message, theme.foreground);
    if let Some(ms) = at.duration_ms {
        form.remark(&format!("{}: {}", words.say(DURATION), lasted(ms)), theme.muted);
    }
    if let Some(agent) = &one.provider_id {
        let model = one.model.iter().map(|model| format!(" · {model}")).collect::<String>();
        form.remark(&format!("{}{model}", form.view.store.agent(agent)), theme.muted);
    }
    if let Some(thread) = at.thread_id.and_then(|id| form.view.store.thread(id)) {
        link(form, &thread.title, Order::Show(Shown::Thread(thread.id)));
    }
    let parent = one.parent_thread_id.map(|id| (Text("Started by", "Lancée par"), id.to_string()));
    let ids = [
        at.thread_id.map(|id| (THREAD, id.to_string())),
        parent,
        at.turn_id.map(|id| (Text("Turn", "Tour"), id.to_string())),
        Some((Text("Run", "Exécution"), one.run_id.clone())),
    ];
    for (name, id) in ids.into_iter().flatten() {
        form.remark(&format!("{} {id}", words.say(name)), theme.muted);
    }
    for (name, value) in at.data.iter().flatten() {
        let value = value.as_str().map_or_else(|| Value::to_string(value), Into::into);
        form.remark(&format!("{name} {value}"), theme.muted);
    }
    form.more(8.0);
}
