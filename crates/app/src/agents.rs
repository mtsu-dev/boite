//! Those a turn gave work to, in a card where it did. One of them alone says its name, its task and what it does now;
//! several say how many they are and how far, and show a row each once the card is open. A workflow has a card too.

use crate::{
    app::Order,
    crew::{self, On, Tally, Tone},
    panel::{self, Goes},
    runs::Fold,
    said::Scene,
    sheet::{Sheet, meta},
    store::Conversation,
    team::{Member, State, Team},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    Time,
    workflows::{Run, RunStatus, StepStatus},
};
use egui::{Align2, Color32, Pos2, Rect, Vec2, pos2, vec2};

pub const HEAD: f32 = 51.0;
/// The middle of the two lines of a card, and of what stands beside both.
const NAME: f32 = 16.5;
const UNDER: f32 = 35.0;
const MIDDLE: f32 = 25.5;
/// So many agents have their mark on the head.
const MARKS: usize = 3;
/// Between two cards of the same place.
const BETWEEN: f32 = 8.0;
/// Under why a workflow did not end well.
const CAUSE: f32 = 26.0;

pub enum Given<'a> {
    /// Those of one place, the first one first.
    Wave(Vec<&'a Member>),
    Run(&'a Run),
}

/// A card, and the message it stands over: the one that came after they were given their work.
pub struct Stands<'a> {
    pub item: usize,
    at: Time,
    given: Given<'a>,
}

impl Stands<'_> {
    /// Whether some of them did not end.
    pub fn goes_on(&self) -> bool {
        match &self.given {
            Given::Wave(members) => members.iter().any(|member| member.goes_on()),
            Given::Run(run) => panel::is_live(run),
        }
    }
}

/// The cards of a conversation, in the order of time. The step of a workflow is told of by the card of the workflow.
pub fn cards<'a>(open: &'a Conversation, team: Option<&'a Team>) -> Vec<Stands<'a>> {
    let place = |at: Time| {
        let item = open.messages.partition_point(|message| message.head.created_at.0 <= at.0);
        // What was said when they began is on a page that nobody read yet.
        (item > 0 || open.before.is_none()).then_some(item)
    };
    let mut all: Vec<Stands> = Vec::new();
    let own = team.iter().flat_map(|team| &team.members);
    for member in own.filter(|member| member.is_own && !open.steps.contains_key(&member.thread)) {
        let Some(item) = place(member.created) else { continue };
        match all.last_mut() {
            Some(Stands { item: before, given: Given::Wave(members), .. }) if *before == item => members.push(member),
            _ => all.push(Stands { item, at: member.created, given: Given::Wave(vec![member]) }),
        }
    }
    let runs = open
        .runs
        .iter()
        .filter_map(|run| Some(Stands { item: place(run.created_at)?, at: run.created_at, given: Given::Run(run) }));
    all.extend(runs);
    all.sort_by_key(|stands| (stands.item, stands.at.0));
    all
}

/// How far those are that were given work together with the ones at work, the steps of a workflow with them.
pub fn wave(open: &Conversation) -> Tally {
    let mut wave = Tally::default();
    for stands in cards(open, open.team.as_ref()).iter().filter(|stands| stands.goes_on()) {
        match &stands.given {
            Given::Wave(members) => wave.add(Tally::of(members.iter().copied())),
            Given::Run(run) => {
                let steps = open.team.iter().flat_map(|team| &team.members);
                let steps = Tally::of(steps.filter(|step| open.steps.get(&step.thread) == Some(&run.id)));
                // A step that did not begin has no conversation yet, and one that is done for each thing has several.
                let is_over = |status| matches!(status, StepStatus::Done | StepStatus::Skipped);
                let (done, all) = run.nodes.iter().fold((0, 0), |(done, all), node| match &node.instances[..] {
                    [] => (done + usize::from(is_over(node.status)), all + 1),
                    each => (done + each.iter().filter(|one| is_over(one.status)).count(), all + each.len()),
                });
                wave.add(Tally { done, all, ..steps });
            }
        }
    }
    wave
}

/// Puts those that stand over this item under what is in the sheet, `over` it and `under` them.
pub fn put(scene: &Scene, item: usize, sheet: &mut Sheet, (over, under): (f32, f32)) {
    let mut before = false;
    for stands in scene.cards.iter().filter(|stands| stands.item == item) {
        let on = On { set: scene.set, store: scene.store, still: !scene.store.connected };
        let card = match &stands.given {
            Given::Wave(members) => match members[..] {
                [member] => one(&on, member, scene.width),
                _ => several(&on, members, scene),
            },
            Given::Run(run) => workflow(&on, scene.open, run, scene.width),
        };
        let top = sheet.size.y + if before { BETWEEN } else { over };
        sheet.place(&card, vec2(0.0, top));
        before = true;
    }
    if before {
        sheet.size.y += under;
    }
}

/// The ground of a card, which tells that what it is about failed.
fn ground(theme: &Theme, size: Vec2, failed: bool) -> Sheet {
    let mut sheet = Sheet::default();
    let place = Rect::from_min_size(Pos2::ZERO, size);
    let (fill, edge) = if failed {
        (theme.card.lerp_to_gamma(theme.danger, 0.05), theme.edge.lerp_to_gamma(theme.danger, 0.34))
    } else {
        (theme.card, theme.border)
    };
    sheet.fill(place, RADIUS_MD, fill, edge);
    sheet
}

/// The marks of the agents they run on, each once, on one tile. Says where the words begin.
fn tile(on: &On, sheet: &mut Sheet, members: &[&Member]) -> f32 {
    let theme = on.set.theme;
    let all = crew::providers(members.iter().copied());
    let shown = all.len().min(MARKS);
    let more = (shown < all.len()).then(|| meta(on.set, format!("+{}", all.len() - shown), theme.muted));
    let wide = shown as f32 * 17.0 + 11.0 + more.as_ref().map_or(0.0, |more| more.size().x + 4.0);
    let place = Rect::from_min_size(pos2(10.0, MIDDLE - 14.0), vec2(wide.max(28.0), 28.0));
    sheet.fill(place, RADIUS_SM, theme.surface_3, Color32::TRANSPARENT);
    for (nth, provider) in all.iter().take(MARKS).enumerate() {
        sheet.sign(pos2(place.left() + 14.0 + nth as f32 * 17.0, MIDDLE), crew::sign(on.store, provider));
    }
    if let Some(more) = more {
        sheet.mark(Align2::RIGHT_CENTER, pos2(place.right() - 6.0, MIDDLE), more);
    }
    place.right() + 10.0
}

/// One alone: who it is and what it was asked, then what it does now, what it needs, or how it ended.
fn one(on: &On, member: &Member, width: f32) -> Sheet {
    let (set, words, theme) = (on.set, on.set.words, on.set.theme);
    let mut sheet = ground(theme, vec2(width, HEAD), member.state == State::Failed);
    let (does, reason) = (crew::does(words, member), crew::reason(words, member));
    let order = crew::opens(member);
    let leads = order.is_some();
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, HEAD));
    crew::press(&mut sheet, place, (&member.name, &does), &[Some(&member.task), reason.as_deref()], order);
    let left = tile(on, &mut sheet, &[member]);
    let right = if leads { width - 34.0 } else { width - 14.0 };
    crew::time(on, &mut sheet, pos2(right, MIDDLE), member);
    crew::mark(on, &mut sheet, member.state, pos2(right - crew::TIME - 8.0, MIDDLE));
    if leads {
        sheet.mark(
            Align2::CENTER_CENTER,
            pos2(width - 18.0, MIDDLE),
            set.icon(icon::CHEVRON_RIGHT, 14.0, theme.subtle),
        );
    }
    let room = right - crew::TIME - 26.0 - left;
    // A name is often made of the first words of the task.
    let is_name =
        member.task.to_lowercase().starts_with(&member.name.trim_end_matches(['\u{2026}', '.']).to_lowercase());
    let mut title = vec![(member.name.clone(), Theme::text(Face::Title, TEXT_META, theme.foreground))];
    if !member.task.is_empty() && !is_name {
        title.push((format!("  {}", member.task), Theme::text(Face::Text, TEXT_META, theme.muted)));
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(left, NAME), crew::inks(set, title, room));
    let plain = Theme::text(Face::Text, TEXT_META, theme.muted);
    let mut under = vec![(does, crew::format(theme, member.state))];
    if let Some(reason) = reason {
        under.push((format!(" · {reason}"), plain));
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(left, UNDER), crew::inks(set, under, room));
    sheet
}

/// How many they are, who needs the person and how far they are, then a row for each once it is open.
fn several(on: &On, members: &[&Member], scene: &Scene) -> Sheet {
    let (set, words, theme, width) = (on.set, on.set.words, on.set.theme, scene.width);
    let fold = Fold::Team(members[0].thread);
    let open = scene.folds.contains(&fold);
    let tall = |member: &&&Member| crew::tall(words, member);
    let rows = if open { members.iter().map(|member| tall(&member)).sum::<f32>() + 5.0 } else { 0.0 };
    let failed = members.iter().any(|member| member.state == State::Failed);
    let mut sheet = ground(theme, vec2(width, HEAD + rows), failed);
    let name = words.subagents(members.len());
    let said = Tally::of(members.iter().copied()).says(words);
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, HEAD));
    let goes = said.iter().map(|(_, said)| &**said).collect::<Vec<_>>().join(", ");
    crew::press(&mut sheet, place, (&name, &goes), &[], Some(Order::Fold(fold)));
    let left = tile(on, &mut sheet, members);
    let room = width - 40.0 - crew::TIME - left;
    let title = set.line(name, Theme::text(Face::Title, TEXT_META, theme.foreground), room);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, NAME), title);
    let comma = Theme::text(Face::Text, TEXT_META, theme.muted);
    let under = said.into_iter().enumerate().flat_map(|(nth, (state, said))| {
        let comma = (nth > 0).then(|| (", ".into(), comma.clone()));
        comma.into_iter().chain([(said, crew::format(theme, state))])
    });
    sheet.mark(Align2::LEFT_CENTER, pos2(left, UNDER), crew::inks(set, under, room));
    span(on, &mut sheet, pos2(width - 36.0, MIDDLE), members);
    let chevron = if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
    sheet.mark(Align2::CENTER_CENTER, pos2(width - 18.0, MIDDLE), set.icon(chevron, 14.0, theme.subtle));
    let mut top = HEAD;
    for member in members.iter().filter(|_| open) {
        let place = Rect::from_min_size(pos2(4.0, top), vec2(width - 8.0, tall(&member)));
        crew::row(on, &mut sheet, (member, &member.name), place, crew::opens(member));
        top = place.bottom();
    }
    sheet
}

/// From when the first of them began to when the last one ended.
fn span(on: &On, sheet: &mut Sheet, right: Pos2, members: &[&Member]) {
    let Some(from) = members.iter().filter_map(|member| member.from).min_by_key(|from| from.0) else { return };
    if members.iter().any(|member| member.goes_on()) {
        return sheet.clock(on.set, Align2::RIGHT_CENTER, right, from, false);
    }
    if let Some(to) = members.iter().filter_map(|member| member.to).max_by_key(|to| to.0) {
        lasted(on, sheet, right, from, to);
    }
}

fn lasted(on: &On, sheet: &mut Sheet, right: Pos2, from: Time, to: Time) {
    let time = on.set.words.lasted((to.0 - from.0) as f32 / 1000.0);
    sheet.mark(Align2::RIGHT_CENTER, right, meta(on.set, time, on.set.theme.muted));
}

/// A workflow: its name, how far it is, a mark for each of its phases, and why it did not end well.
fn workflow(on: &On, open: &Conversation, run: &Run, width: f32) -> Sheet {
    let (set, words, theme) = (on.set, on.set.words, on.set.theme);
    let failed = run.status == RunStatus::Failed;
    let cause = run.error.as_ref().map(|error| panel::run_error(words, run, error));
    let tall = HEAD + if cause.is_some() { CAUSE } else { 0.0 };
    let mut sheet = ground(theme, vec2(width, tall), failed);
    let (goes, progress) = (words.goes(run.status), words.run_line(&panel::progress(words, run), run.created_at));
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, tall));
    let order = Order::Follow(open.thread, run.id);
    let says = format!("{goes} · {progress}");
    crew::press(&mut sheet, place, (&run.name, &says), &[cause.as_deref()], Some(order));
    let tile = Rect::from_min_size(pos2(10.0, MIDDLE - 14.0), vec2(28.0, 28.0));
    sheet.fill(tile, RADIUS_SM, theme.surface_3, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, tile.center(), set.icon(icon::TEAM, 15.0, theme.muted));
    let (left, right) = (tile.right() + 10.0, width - 34.0);
    match run.finished_at {
        Some(to) => lasted(on, &mut sheet, pos2(right, MIDDLE), run.created_at, to),
        None => sheet.clock(set, Align2::RIGHT_CENTER, pos2(right, MIDDLE), run.created_at, false),
    }
    sheet.mark(Align2::CENTER_CENTER, pos2(width - 18.0, MIDDLE), set.icon(icon::CHEVRON_RIGHT, 14.0, theme.subtle));

    let room = right - crew::TIME - 12.0 - left;
    let title = set.line(&run.name, Theme::text(Face::Title, TEXT_META, theme.foreground), room);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, NAME), title);
    let plain = Theme::text(Face::Text, TEXT_META, theme.muted);
    let asking = open.team.iter().flat_map(|team| &team.members);
    let asking = asking.filter(|step| step.state == State::Waits && open.steps.get(&step.thread) == Some(&run.id));
    let asking = Tally::of(asking).says(words).into_iter().map(|(state, said)| (said, crew::format(theme, state)));
    let state = match run.status {
        RunStatus::Running | RunStatus::Paused | RunStatus::Stopped => State::Works,
        RunStatus::Done => State::Done,
        RunStatus::Failed => State::Failed,
    };
    let goes = [(goes.to_owned(), crew::format(theme, state)), (format!(" · {progress}"), plain.clone())];
    let asking = asking.flat_map(|asks| [asks, (" · ".into(), plain.clone())]);
    crew::tone(theme, &mut sheet, pos2(left + 4.0, UNDER), Tone::of(run.status));
    let under = crew::inks(set, asking.chain(goes), room - 13.0);
    let mut at = left + 13.0 + under.size().x + 10.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(left + 13.0, UNDER), under);
    let phases = panel::phases(run);
    // On a page too narrow for them, the words alone say how far it is.
    if at + phases.len() as f32 * 21.0 < left + room {
        for goes in phases {
            let ink = match goes {
                Goes::Idle => theme.surface_3,
                // It stands out here, where the graph has its own ink for what is at work.
                Goes::Live => theme.live,
                Goes::Over | Goes::Failed => panel::ink(theme, goes),
            };
            sheet.fill(Rect::from_min_size(pos2(at, UNDER - 3.0), vec2(18.0, 6.0)), 3, ink, Color32::TRANSPARENT);
            at += 21.0;
        }
    }
    if let Some(cause) = cause {
        let said = set.line(cause, Theme::text(Face::Text, TEXT_META, theme.danger), width - left - 14.0);
        sheet.mark(Align2::LEFT_CENTER, pos2(left, HEAD + 9.0), said);
    }
    sheet
}
