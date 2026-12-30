//! What a mochi has in hand: what it keeps in mind to finish, then the conversations on its desk, those it handles and
//! those it is done with. A question of one is answered here.

use super::{APART, GAP, SIDE, heads, offers};
use crate::{
    app::{Order, Shown, View},
    mochis::{
        Here, What,
        first::{GIVE, NOTHING},
        step::QUEUED,
    },
    order::Row as Standing,
    panel::page::Rows,
    phone,
    sheet::{Act, Look, Setter, Sheet, Sign, meta},
    texts::{DONE_ONES, FAILED, NEEDS_YOU, OPEN_IT, OPEN_LIST, Text, WORKS},
    theme::{Face, Ground, TEXT_META, Theme, icon},
    times::elapsed,
};
use api::{
    Time,
    mochis::{Checks, Origin, PullState, PutOnDesk, Watch, WatchParams, WatchState, WatchedPull, Who},
    notebooks::{Item, ItemState},
    questions::{Answer, AnswerParams, QuestionAnswer, told},
    threads::ThreadStatus,
};
use egui::{Align2, Color32, Galley, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::{f32::consts::TAU, rc::Rc, sync::Arc};

const HANDLES: Text = Text("Working on", "En cours");
const DROP: Text = Text("Take {} off its desk", "Retirer {} de son bureau");
const SILENT: Text = Text("silent for {}", "silencieux depuis {}");
const AWAY: Text = Text("offline", "hors ligne");
/// Where the words of a line begin, and how much is over them.
const TEXT: f32 = SIDE + 26.0;
const OVER: f32 = 6.0;
/// How tall the first line of a title is.
const LINE: f32 = 20.0;
const TILE: f32 = 16.0;

pub fn work(rows: &mut Rows, view: &View, here: &Here, items: &[Item], mut top: f32) {
    let words = view.set.words;
    if !items.is_empty() {
        heads(rows, (icon::LIST_CHECKS, words.say(OPEN_LIST)), items.len(), top);
        items.iter().for_each(|item| kept(rows, view, here, item));
        top = APART - 6.0;
    }
    let mut watches: Vec<_> = here.known.watches.iter().filter(|watch| watch.agent_id == here.profile.id).collect();
    let order = |watch: &&Watch| (watch.created_at.unwrap_or(watch.since), watch.core_id.clone(), watch.thread_id);
    watches.sort_by_cached_key(order);
    let (done, live): (Vec<_>, Vec<_>) = watches.into_iter().partition(|watch| is_done(watch));
    if live.is_empty() && done.is_empty() {
        heads(rows, (icon::LIST_TODO, words.say(HANDLES)), 0, top);
        return offers(rows, view, words.say(NOTHING), (None, words.say(GIVE)), Order::Task);
    }
    for (mark, name, all) in [(icon::LIST_TODO, HANDLES, live), (icon::CHECKS, DONE_ONES, done)] {
        if !all.is_empty() {
            heads(rows, (mark, words.say(name)), all.len(), top);
            all.iter().for_each(|watch| one(rows, view, here, watch));
            top = 6.0;
        }
    }
}

/// What it has not finished. All of it is changed in its brain.
fn kept(rows: &mut Rows, view: &View, here: &Here, item: &Item) {
    let (set, theme) = (view.set, view.set.theme);
    let (mark, ink) = match item.state {
        ItemState::Doing => (icon::CIRCLE, theme.muted),
        ItemState::WaitsUser => (icon::ASKS, theme.live),
        ItemState::WaitsOther => (icon::CLOCK, theme.muted),
    };
    let due = item.due.as_ref().map(|due| meta(set, due, theme.subtle));
    let right = rows.wide - SIDE;
    let end = due.as_ref().map_or(right, |due| right - due.size().x - GAP);
    let said = set.text(&item.text, title(theme.foreground, false), end - TEXT);
    let tall = said.size().y.max(LINE) + 2.0 * OVER;
    let mut sheet = Sheet::default();
    let brain = Order::Mochi(Some(What::Brain(here.profile.id)));
    sheet.press(ground(rows.wide, tall), &*item.text, Look::Bare, brain);
    sheet.mark(Align2::CENTER_CENTER, pos2(SIDE + TILE / 2.0, OVER + LINE / 2.0), set.icon(mark, 14.0, ink));
    sheet.mark(Align2::LEFT_TOP, pos2(TEXT, OVER), said);
    due.into_iter().for_each(|due| sheet.mark(Align2::RIGHT_CENTER, pos2(right, OVER + LINE / 2.0), due));
    sheet.size.y = tall;
    rows.pressed(&item.text, sheet);
}

fn is_done(watch: &Watch) -> bool {
    let merged = watch.pull_request.as_ref().is_some_and(|pull| pull.state == PullState::Merged);
    let rests = matches!(watch.state, WatchState::Idle | WatchState::Done | WatchState::Archived);
    merged && rests || matches!(watch.state, WatchState::Done | WatchState::Archived) && !in_review(watch)
}

/// Its pull request waits for somebody: the conversation is over, what it is for is not.
fn in_review(watch: &Watch) -> bool {
    let is_up = |pull: &WatchedPull| matches!(pull.state, PullState::Draft | PullState::Open);
    watch.pull_request.as_ref().is_some_and(is_up)
}

/// Why it is there.
fn why(origin: Origin) -> Text {
    match origin {
        Origin::Started => Text("It started this", "Lancé par lui"),
        Origin::Entrusted => Text("Handed to it", "Confié à lui"),
        Origin::Followed => Text("It follows this", "Suivi par lui"),
        Origin::Touched => Text("It wrote here", "Il y a écrit"),
    }
}

fn ground(wide: f32, tall: f32) -> Rect {
    Rect::from_min_size(pos2(SIDE - 10.0, 0.0), vec2(wide - 2.0 * SIDE + 20.0, tall))
}

fn title(ink: Color32, done: bool) -> egui::TextFormat {
    let mut format = Theme::text(if done { Face::Text } else { Face::Medium }, TEXT_META, ink);
    format.line_height = Some(TEXT_META * 1.45);
    format
}

/// How it stands, in the one place of a line that says so.
fn stands(sheet: &mut Sheet, set: &Setter, watch: &Watch, at: Pos2) {
    let theme = set.theme;
    let name = match watch.state {
        WatchState::NeedsYou => NEEDS_YOU,
        WatchState::Failed => FAILED,
        WatchState::Working => WORKS,
        WatchState::Queued => QUEUED,
        WatchState::Idle | WatchState::Done | WatchState::Archived => return,
    };
    let ink = match watch.state {
        WatchState::NeedsYou => theme.live,
        WatchState::Failed => theme.danger,
        _ => theme.accent,
    };
    if matches!(watch.state, WatchState::Working | WatchState::Queued) {
        // An arc open at the right that stays still: what moves is in the first part.
        let points = (0..=18).map(|step| at + 3.75 * Vec2::angled(step as f32 / 18.0 * 0.75 * TAU)).collect();
        sheet.shape(Shape::line(points, Stroke::new(1.5, ink)));
    } else {
        sheet.shape(Shape::circle_filled(at, 4.0, ink));
    }
    sheet.told(Rect::from_center_size(at, vec2(12.0, 12.0)), set.words.say(name), true);
}

/// Puts small things after each other, on another line where there is no more room.
struct Flow {
    from: Pos2,
    at: Pos2,
    right: f32,
}

impl Flow {
    const TALL: f32 = 19.0;

    /// Where the next one goes, this wide.
    fn next(&mut self, wide: f32) -> Pos2 {
        if self.at.x > self.from.x && self.at.x + wide > self.right {
            self.at = pos2(self.from.x, self.at.y + Self::TALL + 2.0);
        }
        let at = self.at;
        self.at.x += wide + 8.0;
        at
    }

    fn say(&mut self, sheet: &mut Sheet, said: Arc<Galley>) {
        let at = self.next(said.size().x);
        sheet.text(at + vec2(0.0, (Self::TALL - said.size().y) / 2.0), said);
    }
}

/// A conversation on its desk, with what it asks: an answer here is one there.
fn one(rows: &mut Rows, view: &View, here: &Here, watch: &Watch) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (done, wide) = (is_done(watch), rows.wide);
    let right = wide - SIDE;
    // What takes it off the desk shows under the pointer, over the time. A finger has it beside that.
    let is_apart = phone::is_on(set.ctx) && !view.store.guest;
    let ends = if is_apart { right - 34.0 } else { right };
    // One of another machine is opened there, when this window reaches it.
    let is_own = watch.core_id.is_none();
    let seat = watch.core_id.as_deref().map_or(Some(view.seat), |core| view.machines.seat(core));
    let there = |order: Order| match seat {
        Some(seat) if seat != view.seat => Some(Order::On(seat, Box::new(order))),
        seat => seat.map(|_| order),
    };
    let project = watch.project_id.as_ref().filter(|_| is_own).and_then(|id| view.store.project(id.parse().ok()?));
    let silent = watch.stalled_since.filter(|_| matches!(watch.state, WatchState::Working | WatchState::Queued));

    let mut said = Sheet::default();
    let thread = view.store.thread(watch.thread_id).filter(|thread| is_own && thread.status == ThreadStatus::Running);
    let since = thread.and_then(|thread| Standing::one(view.store, thread).since).filter(|_| silent.is_none());
    let middle = OVER + LINE / 2.0;
    // A clock has the room of the longest time it says in its first hour.
    let room = match since {
        Some(since) => {
            said.clock(set, Align2::RIGHT_CENTER, pos2(ends, middle), since, false);
            meta(set, words.lasted(3538.0), theme.subtle).size().x
        }
        None => {
            let ago = meta(set, words.ago(watch.last_activity_at), theme.subtle);
            let room = ago.size().x;
            said.mark(Align2::RIGHT_CENTER, pos2(ends, middle), ago);
            room
        }
    };
    let mut end = ends - room - GAP;
    if silent.is_none() && !matches!(watch.state, WatchState::Idle | WatchState::Done | WatchState::Archived) {
        stands(&mut said, set, watch, pos2(end - 4.5, middle));
        end -= 9.0 + GAP;
    }
    let name = set.text(&watch.title, title(if done { theme.muted } else { theme.foreground }, done), end - TEXT);
    let mut bottom = OVER + name.size().y.max(LINE);
    said.mark(Align2::LEFT_TOP, pos2(TEXT, OVER), name);

    let mut flow = Flow { from: pos2(TEXT, bottom + 2.0), at: pos2(TEXT, bottom + 2.0), right };
    if let Some(since) = silent {
        let time = elapsed(words, since, Time::now());
        flow.say(&mut said, meta(set, words.fill(SILENT, time), theme.subtle));
    } else if watch.state == WatchState::Queued {
        flow.say(&mut said, meta(set, words.say(QUEUED), theme.subtle));
    }
    let machine = watch.machine.as_deref();
    if let Some(problem) = &watch.unreachable {
        let away = [machine, Some(words.say(AWAY))].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let away = meta(set, away, theme.muted);
        let size = away.size();
        flow.say(&mut said, away);
        said.told(Rect::from_min_size(pos2(flow.at.x - 8.0 - size.x, flow.at.y), size), problem, true);
    } else if let Some(machine) = machine.filter(|_| project.is_none()) {
        flow.say(&mut said, meta(set, machine, theme.subtle));
    }
    if let Some(pull) = &watch.pull_request {
        pulled(&mut said, set, pull, done, &mut flow);
    }
    if flow.at != flow.from {
        bottom = flow.at.y + Flow::TALL;
    }
    if let Some(asked) = &watch.question {
        let mut format = Theme::text(Face::Text, TEXT_META, theme.foreground);
        format.line_height = Some(TEXT_META * 1.5);
        let answers: Vec<_> =
            answers(view, watch).into_iter().filter_map(|(name, order)| Some((name, there(order)?))).collect();
        // Who answers from here reads all of it.
        let text = if answers.is_empty() { told::head(&asked.text) } else { asked.text.clone() };
        let text = set.text(text, format, right - TEXT);
        let tall = text.size().y;
        said.text(pos2(TEXT, bottom + GAP), text);
        bottom += GAP + tall;
        if !answers.is_empty() {
            bottom = options(&mut said, set, answers, (bottom + 8.0, right));
        }
        bottom += 2.0;
    }

    let mut sheet = Sheet::default();
    let place = ground(wide, bottom + OVER);
    let opens = words.fill(OPEN_IT, &watch.title);
    let order = there(Order::Show(Shown::Thread(watch.thread_id)));
    let is_opened = order.is_some();
    if let Some(order) = order {
        sheet.press(place, &*opens, Look::Bare, order);
        sheet.hint(&opens);
    }
    let tile = pos2(SIDE + TILE / 2.0, OVER + 2.0 + TILE / 2.0);
    let square = Rect::from_center_size(tile, vec2(TILE, TILE));
    match project {
        Some(project) => sheet.sign(tile, Sign::Project(Rc::new(project.clone()))),
        None => {
            sheet.fill(square, 5, theme.surface_3, Color32::TRANSPARENT);
            sheet.mark(Align2::CENTER_CENTER, tile, set.icon(icon::MESSAGE_CIRCLE, 10.0, theme.subtle));
        }
    }
    sheet.told(square, words.say(why(watch.origin)), true);
    sheet.place(&said, Vec2::ZERO);
    if !view.store.guest {
        let who = Who { agent_id: Some(here.profile.id), thread_id: None };
        let machine = watch.machine.clone();
        let drop = WatchParams { who, watch_thread_id: watch.thread_id, watched: false, machine };
        let name = words.fill(DROP, &watch.title);
        let center = pos2(right - 8.0, middle);
        let does = Act::Does(Order::tell::<PutOnDesk>(drop));
        if is_apart {
            sheet.tool(set, center, icon::CLOSE, name, does);
        } else {
            let mut tools = Sheet::default();
            // Over the time, which it hides.
            let over = theme.seen(set.ctx, Ground::Page, center).blend(theme.hover);
            tools.fill(
                Rect::from_min_max(pos2(right - room, OVER), pos2(right + 2.0, OVER + LINE)),
                4,
                over,
                Color32::TRANSPARENT,
            );
            tools.tool(set, center, icon::CLOSE, name, does);
            sheet.aside(place, tools);
        }
    }
    sheet.size = vec2(wide, place.bottom());
    if is_opened { rows.pressed(&watch.title, sheet) } else { rows.named(&watch.title, sheet) }
}

/// What can be answered from here to a question of one choice.
fn answers(view: &View, watch: &Watch) -> Vec<(String, Order)> {
    let Some(asked) = &watch.question else { return Vec::new() };
    let give = |answer| Order::tell::<Answer>(AnswerParams::new(watch.thread_id, asked.id, answer));
    let held = view.store.request(watch.thread_id).and_then(|held| held.question()).filter(|held| held.id == asked.id);
    if let Some(held) = held {
        let ways = held.options.iter().filter(|_| !held.is_card());
        let pick = |id: &String| QuestionAnswer { option_ids: vec![id.clone()], ..QuestionAnswer::default() };
        return ways.map(|way| (way.label.clone(), give(pick(&way.id)))).collect();
    }
    // Its card is on another machine, or did not come yet: an option goes by its name.
    let by_name = |name: &String| QuestionAnswer { text: Some(name.clone()), ..QuestionAnswer::default() };
    asked.options.iter().map(|name| (name.clone(), give(by_name(name)))).collect()
}

/// The options of a question, each a button. Says where they end.
fn options(sheet: &mut Sheet, set: &Setter, answers: Vec<(String, Order)>, (mut top, right): (f32, f32)) -> f32 {
    const TALL: f32 = 26.0;
    let mut left = TEXT;
    for (name, order) in answers {
        let label = set.line(&*name, Theme::text(Face::Text, TEXT_META, set.theme.foreground), right - TEXT - 20.0);
        let wide = label.size().x + 20.0;
        if left > TEXT && left + wide > right {
            (left, top) = (TEXT, top + TALL + GAP);
        }
        let place = Rect::from_min_size(pos2(left, top), vec2(wide, TALL));
        sheet.press(place, name, Look::Outline, order);
        sheet.mark(Align2::CENTER_CENTER, place.center(), label);
        left += wide + GAP;
    }
    top + TALL
}

/// How its pull request stands, and the checks of one that is not over.
fn pulled(sheet: &mut Sheet, set: &Setter, pull: &WatchedPull, done: bool, flow: &mut Flow) {
    let (words, theme) = (set.words, set.theme);
    let is_up = matches!(pull.state, PullState::Draft | PullState::Open);
    let ink = match (pull.state, pull.checks) {
        (PullState::Merged, _) => theme.success,
        _ if done => theme.subtle,
        (PullState::Closed, _) | (_, Some(Checks::Failing)) => theme.danger,
        (_, Some(Checks::Passing)) => theme.success,
        _ => theme.subtle,
    };
    let (mark, name) = match pull.state {
        PullState::Open => (icon::PULL_OPEN, Text("PR #{}", "PR #{}")),
        PullState::Draft => (icon::PULL_OPEN, Text("Draft #{}", "Brouillon #{}")),
        PullState::Merged => (icon::PULL_MERGED, Text("PR #{} merged", "PR #{} fusionnée")),
        PullState::Closed => (icon::PULL_CLOSED, Text("PR #{} closed", "PR #{} fermée")),
    };
    let name = meta(set, words.fill(name, pull.number), ink);
    let checks = pull.checks.filter(|_| is_up).map(|checks| {
        let (mark, said) = match checks {
            Checks::Pending => (None, Text("checks running", "vérifications en cours")),
            Checks::Passing => (Some(icon::CIRCLE_CHECK), Text("checks pass", "vérifications OK")),
            Checks::Failing => (Some(icon::CLOSE), Text("checks failing", "vérifications en échec")),
        };
        (mark, meta(set, words.say(said), ink))
    });
    let wide = 16.0 + name.size().x + checks.as_ref().map_or(0.0, |(_, said)| 19.0 + said.size().x);
    let at = flow.next(wide);
    let middle = at.y + Flow::TALL / 2.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(at.x, middle), set.icon(mark, 12.0, ink));
    let after = at.x + 16.0 + name.size().x + 4.0;
    sheet.text(pos2(at.x + 16.0, middle - name.size().y / 2.0), name);
    if let Some((mark, said)) = checks {
        match mark {
            Some(mark) => sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), set.icon(mark, 11.0, ink)),
            None => sheet.spin(pos2(after + 5.5, middle)),
        }
        sheet.text(pos2(after + 15.0, middle - said.size().y / 2.0), said);
    }
}
