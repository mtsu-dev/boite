//! The conversations that left the list, of all projects: those that were put away, with why and until when, and those
//! that were deleted and can still come back.

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    facts::Fact,
    form::{Form, sure_sign, sure_sign_wide},
    menu::{days, opens},
    sheet::{Look, press},
    store::{Change, News, Store},
    texts::{DELETE, OPEN, RESTORE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    times::local,
};
use api::{
    Empty, Json, Problem, ThreadId, Time,
    settings::{TranscriptMode, TranscriptStorage},
    threads::{Archive, ArchiveParams, ArchiveReason, ListArchived, Remove, Thread, ThreadParams},
    trash::{self, Deleted, DeletedThread},
};
use egui::{Align2, Id, Rect, pos2, vec2};
use std::{cmp::Reverse, collections::HashSet, sync::Arc};

pub const TITLE: Text = Text("Archived conversations", "Conversations archivées");
pub const INTRO: Text = Text(
    "The agent of an archived conversation stops. It starts again with the first message after a restore.",
    "L'agent d'une conversation archivée s'arrête. Il repart au premier message après une restauration.",
);
pub const DELETED: Text = Text("Deleted conversations", "Conversations supprimées");
const AWAY: Text = Text("Archived", "Archivées");
const GONE: Text = Text("Deleted", "Supprimées");
const EMPTY: Text =
    Text("No archived conversations on this machine.", "Aucune conversation archivée sur cette machine.");
const NONE_GONE: Text = Text(
    "No deleted conversation to restore on this machine.",
    "Aucune conversation supprimée à restaurer sur cette machine.",
);
const BY_PLUGIN: Text = Text("Archived by plugin {}", "Archivé par le plugin {}");
const DONE: Text = Text("Marked done", "Marqué terminé");
const BY_HAND: Text =
    Text("Archived by you, kept until you delete it", "Archivé par vous, gardé jusqu'à sa suppression");
const GOES: Text = Text("Deleted on {}", "Supprimé le {}");
const ERASED: Text = Text("Permanent deletion: {}", "Suppression définitive : {}");
const LEAVES: Text = Text("Leaves this list: {}", "Quitte cette liste : {}");
const TALL: f32 = 60.0;
const DAY: i64 = 86_400_000;

/// What a person did with them since the page opened.
#[derive(Clone, Default)]
struct Hand {
    gone: bool,
    /// Those that came back: they stay where they were, to be opened.
    back: HashSet<ThreadId>,
    /// Those that are put away, the last one first, as the store was at that number.
    listed: Option<(u64, Arc<[ThreadId]>)>,
}

pub fn asks() -> Vec<Ask> {
    let archived = Ask::by("threads.archived", |link| {
        link.try_ask::<ListArchived>(Default::default(), heard);
    });
    vec![
        archived,
        // On a phone, what the conversations hold is under them.
        Ask::learn::<api::transcripts::Read>(Empty {}),
        Ask::of::<Deleted>(Empty {}, |answer| News::Learned(Fact::record::<Deleted, Vec<DeletedThread>>(answer))),
    ]
}

/// The list is of the store. Why there is none is said on the page, which would wait for ever.
fn heard(answer: Result<Json<Vec<Thread>>, Problem>) -> News {
    match answer {
        Ok(all) => News::read(Ok(all), Change::Archive),
        refused => News::Learned(Fact::record::<ListArchived, Vec<Thread>>(refused)),
    }
}

pub fn show(form: &mut Form) {
    let (view, words) = (form.view, form.view.set.words);
    let kept = Id::unique("archived");
    let mut hand = if opens(form.ui, "archived") {
        Hand::default()
    } else {
        form.ui.data(|data| data.get_temp::<Hand>(kept)).unwrap_or_default()
    };
    if form.goal.take_if(|goal| *goal == words.say(DELETED)).is_some() {
        hand.gone = true;
    }
    let version = view.store.version;
    let all = match hand.listed.take().filter(|(of, _)| *of == version) {
        Some((_, all)) => all,
        None => listed(view.store, &hand.back),
    };
    hand.listed = Some((version, all.clone()));
    let gone = view.store.facts.record::<Deleted, Vec<DeletedThread>>();
    let count = |name: Text, count: Option<usize>| match count {
        Some(count) => format!("{} · {count}", words.say(name)),
        None => words.say(name).into(),
    };
    let tabs = [
        (false, count(AWAY, view.store.archive.then_some(all.len()))),
        (true, count(GONE, gone.and_then(Result::ok).map(Vec::len))),
    ];
    if let Some(gone) = form.tabs(words.say(TITLE), &tabs, hand.gone) {
        hand.gone = gone;
    }
    let mut back = std::mem::take(&mut hand.back);
    form.card("", |form| match (hand.gone, gone) {
        (true, None) => form.wait(),
        (true, Some(Err(reason))) => form.note(reason, form.view.set.theme.danger),
        (true, Some(Ok(gone))) if gone.is_empty() => form.note(words.say(NONE_GONE), form.view.set.theme.muted),
        (true, Some(Ok(gone))) => {
            let leaves = leaves(view.store);
            gone.iter().for_each(|one| line(form, one.thread.id, |form, place| erased(form, place, one, leaves)));
        }
        (false, _) if !view.store.archive => match view.store.facts.record::<ListArchived, Vec<Thread>>() {
            Some(Err(reason)) => form.note(reason, form.view.set.theme.danger),
            _ => form.wait(),
        },
        (false, _) if all.is_empty() => form.note(words.say(EMPTY), form.view.set.theme.muted),
        (false, _) => {
            for thread in all.iter().filter_map(|id| view.store.thread(*id)) {
                line(form, thread.id, |form, place| away(form, place, thread, &mut back));
            }
        }
    });
    hand.back = back;
    form.ui.data_mut(|data| data.insert_temp(kept, hand));
}

/// Those that no list has any more but for the folds of their projects, and those that just came back. What a mochi
/// started for itself, as it does for its memory, is none of them.
fn listed(store: &Store, back: &HashSet<ThreadId>) -> Arc<[ThreadId]> {
    let own = |thread: &&Thread| {
        !thread.incognito
            && (thread.parent_thread_id.is_none() || thread.parent_is_bot && thread.project_id.is_some())
            && (thread.archived || back.contains(&thread.id))
    };
    let mut all: Vec<_> = store.threads.iter().filter(own).map(|thread| (since(thread), thread.id)).collect();
    all.sort_by_key(|(since, _)| Reverse(*since));
    all.into_iter().map(|(_, id)| id).collect()
}

fn since(thread: &Thread) -> Time {
    match &thread.archive_reason {
        Some(ArchiveReason::Plugin { archived_at, .. }) => *archived_at,
        None => thread.archived_at.or(thread.done_at).unwrap_or(thread.updated_at),
    }
}

/// How many days one that was deleted stays, and whether it is erased then or only packed.
fn leaves(store: &Store) -> Option<(i64, bool)> {
    let usual = || Some(days(store, "threadDeletionRetentionDays", 30) as i64).filter(|days| *days > 0);
    let chosen = store.settings.get("transcriptStorage").and_then(|kept| {
        // The modes are the core's own.
        serde_json::from_value::<TranscriptStorage>(kept.clone()).ok()
    });
    let Some(chosen) = chosen else { return usual().map(|days| (days, true)) };
    match chosen.mode {
        TranscriptMode::Delete => Some((0, false)),
        TranscriptMode::Classic => Some((7, false)),
        TranscriptMode::Storage => Some((30, false)),
        TranscriptMode::Custom => {
            let Some(custom) = chosen.custom else { return usual().map(|days| (days, false)) };
            let first = [custom.deleted_compact_days, custom.deleted_erase_days].into_iter().flatten();
            first.map(|days| (i64::from(days.0), false)).min()
        }
    }
}

/// The room of one, which is drawn when it is in sight.
fn line(form: &mut Form, id: ThreadId, inside: impl FnOnce(&mut Form, Rect)) {
    let place = form.room(TALL);
    if form.is_near(place) {
        form.part(id, true, |form| inside(form, place));
    }
}

/// One that was put away: it opens to be read, comes back, or goes.
fn away(form: &mut Form, place: Rect, thread: &Thread, back: &mut HashSet<ThreadId>) {
    let (view, set, words) = (form.view, form.view.set, form.view.set.words);
    let (mut right, middle, thread_id) = (place.right(), place.center().y, thread.id);
    if thread.parent_thread_id.is_none() && thread.agent_session_id.is_none() {
        let what = (&*thread.title, words.say(DELETE));
        let wide = sure_sign_wide(form.ui, set, what);
        let sign = Rect::from_min_max(pos2(right - wide, place.top()), pos2(right, place.bottom()));
        if sure_sign(form.ui, set, sign, what, icon::TRASH) {
            form.orders.push(Order::tell::<Remove>(ThreadParams { thread_id }));
        }
        right -= wide + 6.0;
    }
    let open = Order::Show(Shown::Thread(thread_id));
    if !thread.archived {
        if form.end(&mut right, middle, (None, words.say(OPEN)), Look::Outline).clicked() {
            form.orders.push(open);
            return;
        }
    } else if form.end(&mut right, middle, (Some(icon::ARCHIVE), words.say(RESTORE)), Look::Outline).clicked() {
        back.insert(thread_id);
        let params = ArchiveParams { thread_id, archived: Some(false), only_if_idle: false };
        form.orders.push(Order::tell::<Archive>(params));
    }
    let why = match &thread.archive_reason {
        Some(ArchiveReason::Plugin { by, .. }) => words.fill(BY_PLUGIN, &by.plugin_name),
        None => words.say(if thread.done_at.is_some() { DONE } else { BY_HAND }).into(),
    };
    let kept = days(view.store, "threadDoneRetentionDays", 3) as i64;
    let goes = thread.done_at.filter(|_| kept > 0 && thread.archived);
    let goes = goes.map(|at| words.fill(GOES, words.date(local(Time(at.0 + kept * DAY)))));
    let about = [project(&view, thread), thread.archived.then_some(why), goes];
    if said(form, place.with_max_x(right - 8.0), thread, (about, Some(words.ago(since(thread))))) {
        form.orders.push(open);
    }
}

/// One that was deleted, which can come back until it is gone for good.
fn erased(form: &mut Form, place: Rect, one: &DeletedThread, leaves: Option<(i64, bool)>) {
    let (view, words, thread) = (form.view, form.view.set.words, &one.thread);
    let mut right = place.right();
    let sign = (Some(icon::ARCHIVE), words.say(RESTORE));
    if form.end(&mut right, place.center().y, sign, Look::Outline).clicked() {
        form.orders.push(Order::tell::<trash::Restore>(ThreadParams { thread_id: thread.id }));
    }
    let until = leaves.map(|(days, erased)| {
        let at = Time(one.deleted_at.0 + days * DAY);
        words.fill(if erased { ERASED } else { LEAVES }, format!("{}, {}", words.date(local(at)), words.clock(at)))
    });
    let place = place.with_max_x(right - 8.0);
    said(form, place, thread, ([project(&view, thread), until, None], None));
}

fn project(view: &View, thread: &Thread) -> Option<String> {
    thread.project_id.and_then(|id| view.store.project(id)).map(|project| project.name.clone())
}

/// Its title, over what there is to know of it. Says whether it was pressed, when it can be.
fn said(form: &mut Form, place: Rect, thread: &Thread, (about, ago): ([Option<String>; 3], Option<String>)) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let about = about.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let pressed = ago.is_some() && {
        let ground = place.shrink2(vec2(0.0, 5.0)).expand2(vec2(8.0, 0.0));
        let pressed = press(form.ui, Id::unique(("away", thread.id)), ground, &thread.title, Look::Bare, theme);
        form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*about));
        pressed.clicked()
    };
    let mut wide = place.width();
    if let Some(ago) = &ago {
        let ago = set.line(ago, Theme::text(Face::Text, TEXT_META, theme.subtle), 160.0);
        wide -= ago.size().x + 12.0;
        let place = Align2::RIGHT_CENTER.anchor_size(place.right_center() - vec2(0.0, 10.0), ago.size());
        form.ui.painter().galley(place.min, ago, theme.subtle);
    }
    let title = set.line(&thread.title, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), wide);
    let about = set.line(about, Theme::text(Face::Text, TEXT_META, theme.muted), place.width());
    let at = pos2(place.left(), place.center().y - 10.0 - title.size().y / 2.0);
    let under = pos2(place.left(), place.center().y + 11.0 - about.size().y / 2.0);
    if ago.is_some() {
        form.ui.painter().galley(at, title, theme.foreground);
        form.ui.painter().galley(under, about, theme.muted);
    } else {
        form.read(at, title, theme.foreground);
        form.read(under, about, theme.muted);
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_said_on_the_page() {
        let refused = Problem { code: 1, message: "Not now".into(), data: None };
        let News::Learned(fact) = heard(Err(refused)) else { panic!("the page never hears of it") };
        let mut store = Store::default();
        store.facts.keep(fact);
        assert!(matches!(store.facts.record::<ListArchived, Vec<Thread>>(), Some(Err("Not now"))));
    }
}
