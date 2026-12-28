//! What opened a turn that nobody typed, and on what a turn ran when that is not what the one before ran on.

use super::{Scene, line::Line, woken::split};
use crate::{
    mail, markdown,
    runs::Fold,
    sheet::{Setter, Sheet},
    store::{Message, Store},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    web::points,
    words::Words,
};
use api::{
    messages::{Part, Role},
    turns::{Execution, Given, Handover, Operation, Side, Turn},
};
use egui::{Color32, Galley, Rect, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

const ROUND: Text = Text("Council round {}: {topic}", "Conseil, tour {}\u{a0}: {topic}");
const ENDED: Text = Text("Council ended: {}", "Fin du conseil\u{a0}: {}");
const STANDARD: Text = Text("standard", "standard");
const BY_ITSELF: Text = Text("default", "par défaut");
const PENDING: Text = Text("Used from your next message", "Utilisé dès votre prochain message");
const HANDED: Text = Text("context handed over", "contexte transmis");
const RESUMED: Text = Text("session resumed", "session reprise");
const FRESH: Text = Text(
    "A new session started on excerpts of this conversation, not on what the previous one held.",
    "Une nouvelle session a démarré sur des extraits de cette conversation, pas sur ce que la précédente contenait.",
);
const CAME_BACK: Text = Text(
    "The session left on this account came back and read only what it had missed.",
    "La session laissée sur ce compte est revenue et n'a lu que ce qu'elle avait manqué.",
);
/// No wider than this, the words of a wake wrap: none is lost.
const NARROW: f32 = 560.0;
/// Between a line and what ended before it.
pub(super) const OVER: f32 = 6.0;

/// What a text of the core is in the conversation, without what only the agent reads.
pub(super) fn label(message: &Message) -> Option<&str> {
    message.parts.iter().find_map(|part| match part {
        Part::Text(text) => Some(points::shown(text)),
        _ => None,
    })
}

/// What woke the agent, in the place of a prompt that nobody wrote. What it read unfolds under it.
pub(super) fn wake(scene: &Scene, message: &Message) -> Option<Sheet> {
    let Scene { set, open, width, .. } = *scene;
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id)?;
    let operation = turn.execution.operation?;
    let typed = message.head.role == Role::User && !matches!(operation, Operation::Routine | Operation::Event);
    let text = message.parts.iter().find_map(|part| if let Part::Text(text) = part { Some(text) } else { None });
    let council = text.and_then(|text| text.more.get("council"));
    // Letters have cards of their own, which stand under what a council found when both came.
    let letters = text.filter(|text| mail::is(&text.text));
    let only_letters = letters.is_some() && council.is_none();
    if message.head.role == Role::Assistant || typed || only_letters || !opens(scene, message) {
        return None;
    }
    let said = match council.and_then(|council| Some((council.get("topic")?.as_str()?, council.get("round")))) {
        Some((topic, Some(round))) if !round.is_null() => set.words.fill(ROUND, round).replace("{topic}", topic),
        Some((topic, _)) => set.words.fill(ENDED, topic),
        None => label(message).unwrap_or_default().trim().to_string(),
    };
    let (mark, origin, result) = split(set.words, operation, &said)?;
    let time = set.words.moment(message.head.created_at);
    let mut line = Line::new(set);
    line.icon(0.0, mark, set.theme.subtle);
    if width < NARROW {
        line.add(6.0, wrapped(set, [&origin, &result, &time], width - 40.0));
    } else {
        line.words(6.0, &origin, set.theme.muted);
        if !result.is_empty() {
            line.clip(8.0, &result, set.theme.muted, width - 90.0);
        }
        line.words(8.0, &time, set.theme.subtle);
    }
    let read = text.map(|text| mail::page(&text.text).trim()).filter(|read| !read.is_empty() && *read != said);
    let fold = Fold::Wake(message.head.id);
    let unfolded = read.is_some() && scene.folds.contains(&fold);
    let name = if result.is_empty() { origin } else { format!("{origin} · {result}") };
    let mut sheet = Sheet::default();
    let tall = line.tall;
    line.put(&mut sheet, 0.0, &name, read.map(|_| (unfolded, fold)));
    sheet.size = vec2(width, tall);
    if let Some(read) = read.filter(|_| unfolded) {
        note(set, &mut sheet, read, width);
    }
    let mut whole = Sheet::default();
    whole.place(&sheet, vec2(0.0, OVER));
    if let Some(letters) = letters.filter(|letters| mail::has(&letters.text)) {
        let below = whole.size.y + OVER;
        whole.place(&mail::cards(set, scene.store, open.thread, &letters.text, width), vec2(0.0, below));
    }
    whole.size.y += super::GAP;
    Some(whole)
}

/// Where a wake came from, what happened and when, on as many lines as they take.
fn wrapped(set: &Setter, said: [&str; 3], width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let inks = [set.theme.muted, set.theme.muted, set.theme.subtle];
    for (words, ink) in said.into_iter().zip(inks).filter(|(words, _)| !words.is_empty()) {
        let gap = if job.is_empty() { 0.0 } else { 8.0 };
        job.append(words, gap, Theme::text(Face::Text, TEXT_META, ink));
    }
    set.job(job)
}

/// Words that unfold under a line.
pub(super) fn note(set: &Setter, sheet: &mut Sheet, words: &str, width: f32) {
    let words = markdown::plain(set, words, TEXT_META, set.theme.muted, width - 24.0);
    let ground = Rect::from_min_size(pos2(0.0, sheet.size.y + 4.0), vec2(width, words.size.y + 16.0));
    sheet.fill(ground, RADIUS_MD, set.theme.surface_2, Color32::TRANSPARENT);
    sheet.place(&words, ground.min.to_vec2() + vec2(12.0, 8.0));
    sheet.size = vec2(width, ground.bottom() + 4.0);
}

/// Whether a message is the first of its turn.
fn opens(scene: &Scene, message: &Message) -> bool {
    let first = scene.open.messages.iter().find(|other| other.head.turn_id == message.head.turn_id);
    first.is_some_and(|first| first.head.id == message.head.id)
}

/// What a turn runs on that the one before it did not, over its first message.
pub(super) fn switched(scene: &Scene, message: &Message) -> Option<Sheet> {
    if message.head.role == Role::Assistant || !opens(scene, message) {
        return None;
    }
    let turn = scene.open.turns.iter().find(|turn| turn.id == message.head.turn_id)?;
    let switch = turn.switched.as_ref()?;
    let after = switch.handover.map(|given| if given.session == Given::Resumed { RESUMED } else { HANDED });
    let fold = Fold::Switch(turn.id);
    let open = scene.folds.contains(&fold);
    let opens = switch.handover.map(|_| (open, fold));
    let mut sheet = change(scene, (&switch.from, &switch.to), after, opens, false);
    if let Some(given) = switch.handover.filter(|_| open) {
        let why = scene.set.words.say(if given.session == Given::Resumed { CAME_BACK } else { FRESH });
        note(scene.set, &mut sheet, &format!("{why}\n{}", counts(scene.set.words, given)), scene.width);
    }
    sheet.size.y += super::GAP;
    Some(sheet)
}

/// What the next turn will run on, when the person chose something else since the last one.
pub(super) fn pending(scene: &Scene) -> Option<Sheet> {
    let started = |turn: &&Turn| turn.started_at.is_some() && turn.execution.operation != Some(Operation::Keepalive);
    let last = scene.open.turns.iter().filter(started).max_by_key(|turn| turn.started_at.map(|at| at.0))?;
    let thread = scene.store.thread(scene.open.thread)?;
    let to = Side {
        provider_id: thread.provider_id.clone(),
        account_id: thread.account_id,
        model: thread.model.clone(),
        effort: thread.effort.clone(),
        speed: thread.speed.clone(),
        account: String::new(),
    };
    let from = stated(&last.execution);
    let of = |side: &Side| {
        let Side { provider_id, model, effort, speed, .. } = side;
        (provider_id.clone(), side.account_id, model.clone(), effort.clone(), speed.clone())
    };
    (of(&from) != of(&to)).then(|| change(scene, (&from, &to), Some(PENDING), None, true))
}

/// What a turn began on: others may have changed it on the way.
fn stated(on: &Execution) -> Side {
    let (effort, speed) = match &on.started_on {
        Some(started) => (started.effort.clone(), started.speed.clone()),
        None => (on.effort.clone(), on.speed.clone()),
    };
    let (provider_id, model) = (on.provider_id.clone(), on.model.clone());
    Side { provider_id, account_id: on.account_id, model, effort, speed, account: String::new() }
}

/// Both sides of a change, each with only what changed.
fn change(
    scene: &Scene,
    (from, to): (&Side, &Side),
    after: Option<Text>,
    opens: Option<(bool, Fold)>,
    comes: bool,
) -> Sheet {
    let Scene { set, store, width, .. } = *scene;
    let theme = set.theme;
    let (lead, before, now) = sides(store, set.words, from, to);
    let agents = from.provider_id != to.provider_id;
    let mut line = Line::new(set);
    line.agent(0.0, store, &from.provider_id);
    line.comes = comes;
    if let Some(lead) = &lead {
        line.words(5.0, lead, theme.foreground);
        line.words(5.0, "·", theme.subtle);
    }
    line.words(5.0, &before, theme.muted);
    line.icon(6.0, icon::ARROW_RIGHT, theme.subtle);
    if agents {
        line.agent(6.0, store, &to.provider_id);
    }
    line.words(5.0, &now, theme.foreground);
    let mut name = format!("{} {before} → {now}", lead.unwrap_or_default()).trim().to_string();
    if let Some(after) = after {
        let after = set.words.say(after);
        // What has yet to happen is told under the pointer.
        if !comes {
            line.words(6.0, &format!("· {after}"), theme.subtle);
        }
        name.extend([", ", after]);
    }
    line.ruled(width, &name, opens)
}

/// What both share, said once, then each side: the model, the effort, the speed and the account, where they differ.
fn sides(store: &Store, words: &Words, from: &Side, to: &Side) -> (Option<String>, String, String) {
    let agents = from.provider_id != to.provider_id;
    let model = agents || from.model != to.model;
    let account = !agents && from.account_id != to.account_id;
    let side = |own: &Side| {
        let known = known(store, own);
        let mut said = Vec::new();
        if model {
            said.push(called(store, own));
        }
        if from.effort != to.effort {
            let level = |id: &String| {
                let levels = known.and_then(|model| model.effort.as_ref()).map(|effort| &effort.levels);
                let level = levels.and_then(|levels| levels.iter().find(|level| level.id == *id));
                level.map_or(id.clone(), |level| words.level(level).to_lowercase())
            };
            said.extend(own.effort.as_ref().map(level).or_else(|| (!model).then(|| words.say(BY_ITSELF).into())));
        }
        if from.speed != to.speed {
            let speeds = known.map(|model| &model.speeds);
            said.push(own.speed.as_ref().map_or(words.say(STANDARD).into(), |id| {
                let speed = speeds.and_then(|speeds| speeds.iter().find(|speed| speed.id == *id));
                speed.map_or(id.clone(), |speed| words.level(speed).to_lowercase())
            }));
        }
        let mut said = said.join(" ");
        if account {
            let known = store.accounts.iter().find(|account| account.id == own.account_id);
            let label = if own.account.is_empty() { known.map_or("", |known| &known.label) } else { &own.account };
            said = [&*said, label].into_iter().filter(|said| !said.is_empty()).collect::<Vec<_>>().join(", ");
        }
        said
    };
    ((!model).then(|| called(store, to)), side(from), side(to))
}

fn known<'a>(store: &'a Store, side: &Side) -> Option<&'a api::providers::Model> {
    let id = side.model.as_ref()?;
    store.provider(&side.provider_id)?.models.iter().find(|model| model.id == *id)
}

/// A model as an answer is signed: by its name, or by its agent when it has none of its own.
fn called(store: &Store, side: &Side) -> String {
    let agent = || store.agent(&side.provider_id).to_string();
    let Some(id) = &side.model else { return agent() };
    let name = known(store, side).map_or(id, |model| &model.name);
    if is_bare(id, name) { agent() } else { name.clone() }
}

/// Whether a model is only what its agent picks by itself. Who serves one, before its id or after its name, says nothing
/// of that.
fn is_bare(id: &str, name: &str) -> bool {
    let has = |text: &str, word: &str| {
        text.split(|sign: char| !sign.is_alphanumeric()).any(|part| part.eq_ignore_ascii_case(word))
    };
    let own = name.rsplit_once(" · ").map_or(name, |(own, _)| own);
    let start = id.split(['[', '(']).next().filter(|start| !start.contains('/')).unwrap_or_default();
    ["default", "auto"].iter().any(|word| has(own, word) || has(start, word))
}

/// What of the conversation was told to the new session.
fn counts(words: &Words, given: Handover) -> String {
    let count = |count: usize, one: Text, many: Text| words.fill(if count == 1 { one } else { many }, count);
    let whole = count(
        given.full,
        Text("{} message in full", "{} message entier"),
        Text("{} messages in full", "{} messages entiers"),
    );
    let cut = count(given.cut, Text("{} shortened", "{} raccourci"), Text("{} shortened", "{} raccourcis"));
    let left =
        count(given.omitted, Text("{} left out", "{} laissé de côté"), Text("{} left out", "{} laissés de côté"));
    let signs = count(given.chars, Text("{} character", "{} caractère"), Text("{} characters", "{} caractères"));
    let said = [Some(whole), (given.cut > 0).then_some(cut), (given.omitted > 0).then_some(left), Some(signs)];
    said.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::is_bare;

    #[test]
    fn who_serves_a_model_does_not_make_it_the_pick_of_its_agent() {
        assert!(!is_bare("auto/deepseek-v4.1-flash-1214", "DeepSeek V4.1 Flash 1214 · Auto"));
        for (id, name) in
            [("auto", "Auto"), ("default[1m]", "Opus"), ("openrouter/auto", "Auto"), ("a", "Default (best)")]
        {
            assert!(is_bare(id, name), "{id}");
        }
    }
}
