//! What a mochi may do, and when it writes to its person.

use super::{Here, beside, head};
use crate::{
    form::{Field, Form, switch},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, Theme},
    words::Words,
};
use api::{
    mochis::{Notify, Rights},
    routines::{Builtin, Save, SaveParams, Schedule},
};
use egui::{Rect, StrokeKind, pos2, vec2};
use serde_json::{Value, json};

const MAY: Text = Text("What it may do", "Ce qu'il a le droit de faire");
const MAY_HINT: Text = Text(
    "One rule per line: 8 per list, 120 characters per rule at most. Only you change them; the mochi reads them as instructions.",
    "Une règle par ligne\u{a0}: 8 par liste, 120 caractères par règle au plus. Vous seul les changez\u{a0}; le mochi les lit comme des consignes.",
);
const ALONE: Text = Text("Alone", "Seul");
const ASKS: Text = Text("Shows you and waits", "Vous montre et attend");
const NEVER: Text = Text("Never, even with your go", "Jamais, même avec votre feu vert");
const A_LINE: Text = Text("One rule per line", "Une règle par ligne");
/// How many rules a list has at most, and how many letters a rule.
const MANY: usize = 8;
const LONG: usize = 120;
const TOO_MANY: Text =
    Text("{} rules here: keep 8 at most, one per line.", "{} règles ici\u{a0}: gardez-en 8 au plus, une par ligne.");
const TOO_LONG: Text = Text(
    "A rule holds 120 characters at most: shorten the longest one.",
    "Une règle tient en 120 caractères au plus\u{a0}: raccourcissez la plus longue.",
);
const TWICE: Text =
    Text("\"{}\" is listed twice: keep it once.", "«\u{a0}{}\u{a0}» figure deux fois\u{a0}: gardez-la une seule fois.");
/// The core has them in English whatever the window speaks: two mochis that begin with them have the same ones.
const PROPOSED: Text = Text(
    "read|search|prepare a fix or a draft|commit locally;push|merge|send a message or a mail|write to an outside service|touch a server|spend money;force-push|delete a conversation|read a password",
    "lire|chercher|préparer un correctif ou un brouillon|commiter en local;pousser|fusionner|envoyer un message ou un mail|écrire sur un service extérieur|toucher un serveur|dépenser;force-push|supprimer une conversation|lire un mot de passe",
);
/// What the core calls one of them otherwise than the window does.
const STORED: (&str, &str) = ("delete a conversation", "delete a thread");
const NO_RULES: Text =
    Text("No rules yet: it works as it always has.", "Aucune règle pour l'instant\u{a0}: il fait comme avant.");
const PROPOSE: Text = Text("Start from the proposed lists", "Partir des listes proposées");

const WRITES: Text = Text("When it writes to you", "Quand il vous écrit");
const WRITES_HINT: Text = Text(
    "Between your messages it works quietly and writes only as set here.",
    "Entre vos messages, il travaille en silence et n'écrit que comme indiqué ici.",
);
const NOTIFY: Text = Text("Notify me", "Me prévenir");
const NOTIFY_HINT: Text = Text("What it tells you between your messages.", "Ce qu'il vous dit entre vos messages.");
const MODES: [(Notify, Text); 3] = [
    (Notify::WhenNeeded, Text("When needed", "Quand c'est utile")),
    (Notify::EachStep, Text("At each step", "À chaque étape")),
    (Notify::MorningOnly, Text("Only in the morning brief", "Seulement au point du matin")),
];
const WATCH: Text = Text("Watch", "Veille");
const WATCH_HINT: Text = Text(
    "How often its routines with a check look for news. A check that finds nothing new costs nothing.",
    "À quel rythme ses routines avec une vérification cherchent du nouveau. Une vérification qui ne trouve rien ne coûte rien.",
);
const OWN_PACE: Text = Text("Each routine's own pace", "Le rythme de chaque routine");
const DAILY: Text = Text("Once a day", "Une fois par jour");
pub const MORNING: Text = Text("Morning brief", "Point du matin");
const MORNING_HINT: Text = Text(
    "Three lines at most: what waits for you, what moved since yesterday, one suggestion. Nothing to say, no message.",
    "Trois lignes au plus\u{a0}: ce qui vous attend, ce qui a bougé depuis hier, une proposition. Rien à dire, aucun message.",
);
/// What the core asks for by itself, in the words of `packages/contracts/src/agents.ts`.
const BRIEF: &str = "Morning brief: at most three short lines, in the user's language. \"For you\": start with overdue items, deadlines today, decisions and blockers. \"Moved\": what changed since yesterday on your desk and in projects named in your instructions or by the user (pull requests, threads, CI), from `boite threads` and your desk. \"I suggest\": one action. Check what you name. If nothing waits and nothing moved, reply with only `[quiet] <what you checked>`.";
const NINE: &str = "09:00";

pub fn proposed() -> Rights {
    let mut lists =
        PROPOSED.0.split(';').map(|list| list.split('|').map(|rule| turned(Words::of("en"), rule, false)).collect());
    let mut next = || lists.next().unwrap_or_default();
    Rights { alone: next(), ask: next(), never: next() }
}

/// A rule in another language when it is one of those proposed: as the window says it, or as the core has it.
fn turned(words: &Words, rule: &str, is_shown: bool) -> String {
    let rule = rule.split_whitespace().collect::<Vec<_>>().join(" ");
    let all = |text: &'static str| text.split([';', '|']);
    let [from, to] = if is_shown { [PROPOSED.0, words.say(PROPOSED)] } else { [words.say(PROPOSED), PROPOSED.0] };
    let rule = if is_shown && rule.eq_ignore_ascii_case(STORED.1) { STORED.0.into() } else { rule };
    let known = all(from).zip(all(to)).find(|(from, _)| from.to_lowercase() == rule.to_lowercase());
    let said = known.map_or(rule, |(_, to)| to.into());
    if !is_shown && said.eq_ignore_ascii_case(STORED.0) { STORED.1.into() } else { said }
}

/// The rules of a list as they were written, a line for each.
fn read(words: &Words, written: &str) -> Vec<String> {
    written.lines().map(|line| turned(words, line, false)).filter(|line| !line.is_empty()).collect()
}

/// Why the core would refuse this list.
fn wrong(words: &Words, list: &[String]) -> Option<String> {
    if list.len() > MANY {
        return Some(words.fill(TOO_MANY, list.len()));
    }
    if list.iter().any(|rule| rule.chars().count() > LONG) {
        return Some(words.say(TOO_LONG).into());
    }
    let twice =
        |(nth, rule): &(usize, &String)| list[..*nth].iter().any(|one| one.to_lowercase() == rule.to_lowercase());
    list.iter().enumerate().find(twice).map(|(_, rule)| words.fill(TWICE, turned(words, rule, true)))
}

/// When it tells its person, as a card about it says it.
pub fn notifies(words: &Words, mode: &Value) -> String {
    let known = MODES.iter().find(|(known, _)| json!(known) == *mode);
    known.map_or_else(|| mode.to_string(), |(_, name)| words.say(*name).into())
}

/// What one of the three lists is called, by its key.
pub fn called(list: &str) -> Option<Text> {
    match list {
        "alone" => Some(ALONE),
        "ask" => Some(ASKS),
        "never" => Some(NEVER),
        _ => None,
    }
}

/// The three lists, a rule per line. Gives them once one is another, and says whether one cannot be taken as it is.
pub fn lists(form: &mut Form, rights: &Rights) -> (Option<Rights>, bool) {
    let words = form.view.set.words;
    let (mut changed, mut is_wrong) = (None, false);
    form.card(words.say(MAY), |form| {
        form.note(words.say(MAY_HINT), form.view.set.theme.muted);
        if *rights == Rights::default()
            && form.button(words.say(NO_RULES), "", words.say(PROPOSE), crate::sheet::Look::Outline)
        {
            changed = Some(proposed());
        }
        let named = [ALONE, ASKS, NEVER].map(|name| words.say(name));
        let own = [&rights.alone, &rights.ask, &rights.never]
            .map(|list| list.iter().map(|rule| turned(words, rule, true)).collect::<Vec<_>>().join("\n"));
        boxes(form, named, &own, |form, nth, written| {
            let name = named[nth];
            let lines = written.as_deref().map(|written| read(words, written));
            let problem = lines.as_deref().and_then(|lines| wrong(words, lines));
            // The person mends them where they wrote them.
            if let (Some(written), Some(_)) = (written, &problem) {
                form.put_back(name, written);
            }
            let held = form.held(name).and_then(|held| wrong(words, &read(words, held)));
            if let Some(problem) = held {
                is_wrong = true;
                form.remark(&problem, form.view.set.theme.danger);
            }
            if let Some(lines) = lines.filter(|_| problem.is_none()) {
                let mut all = rights.clone();
                *[&mut all.alone, &mut all.ask, &mut all.never][nth] = lines;
                changed = Some(all);
            }
        });
    });
    (changed, is_wrong)
}

/// The three lists: the first two beside each other with room for that, and what it never does under them, apart. `then`
/// has what was written in each one, under its row.
fn boxes(
    form: &mut Form,
    named: [&'static str; 3],
    own: &[String; 3],
    mut then: impl FnMut(&mut Form, usize, Option<String>),
) {
    const HEAD: f32 = 30.0;
    const BETWEEN: f32 = 8.0;
    let (set, wide) = (form.view.set, form.wide());
    let theme = set.theme;
    let is_pair = wide >= 560.0;
    let pair = if is_pair { (wide - BETWEEN) / 2.0 } else { wide };
    let wides = [pair, pair, wide];
    let talls: [f32; 3] = std::array::from_fn(|nth| {
        let text = form.held(named[nth]).unwrap_or(&own[nth]);
        // One more line, to write the next rule on.
        HEAD + form.tall(&format!("{text}\n"), wides[nth])
    });
    let mut written = [None, None, None];
    let rows: &[&[usize]] = if is_pair { &[&[0, 1], &[2]] } else { &[&[0], &[1], &[2]] };
    for row in rows {
        let tall = row.iter().map(|nth| talls[*nth]).fold(0.0, f32::max);
        let room = form.more(tall + BETWEEN);
        for (at, nth) in row.iter().copied().enumerate() {
            let left = room.left() + at as f32 * (pair + BETWEEN);
            let place = Rect::from_min_size(pos2(left, room.top()), vec2(wides[nth], tall));
            let edge = if form.has(named[nth]) { theme.composer_focus } else { theme.edge };
            let line = Theme::hairline(theme.card.blend(edge));
            form.ui.painter().rect_stroke(place, RADIUS_MD, line, StrokeKind::Inside);
            let ink = if nth == 2 { theme.danger } else { theme.foreground };
            let name = set.line(named[nth], Theme::text(Face::Title, TEXT_BODY, ink), wides[nth] - 24.0);
            form.ui.painter().galley(place.min + vec2(12.0, 8.0), name, ink);
            let look = Field { hint: set.words.say(A_LINE), tall: true, bare: true, ..Field::default() };
            written[nth] = form.write(place.with_min_y(place.top() + HEAD - 6.0), named[nth], &own[nth], look);
        }
        row.iter().for_each(|nth| then(form, *nth, written[*nth].take()));
    }
}

pub fn rights(form: &mut Form, here: &Here) {
    let rights = here.profile.own.rights.clone().unwrap_or_default();
    if let Some(changed) = lists(form, &rights).0 {
        form.orders.push(head::put(here, json!({ "rights": changed })));
    }
}

pub fn writes(form: &mut Form, here: &Here) {
    let (words, own) = (form.view.set.words, &here.profile.own);
    form.about(words.say(WRITES_HINT));
    form.card(words.say(WRITES), |form| {
        let modes = MODES.map(|(mode, name)| (mode, words.say(name).to_string()));
        if let Some(mode) = form.pick(words.say(NOTIFY), words.say(NOTIFY_HINT), &modes, own.notify.unwrap_or_default())
        {
            form.orders.push(head::put(here, json!({ "notify": mode })));
        }
        let pace = |minutes: u32| match minutes {
            0 => words.say(OWN_PACE).to_string(),
            1440 => words.say(DAILY).to_string(),
            _ if minutes >= 60 => {
                words.either(format!("Every {} h", minutes / 60), format!("Toutes les {} h", minutes / 60))
            }
            _ => words.either(format!("Every {minutes} min"), format!("Toutes les {minutes} min")),
        };
        let now = own.watch_minutes.unwrap_or_default();
        let mut paces = vec![0, 15, 30, 60, 120, 360, 1440];
        if !paces.contains(&now) {
            paces.push(now);
        }
        let paces: Vec<_> = paces.into_iter().map(|minutes| (minutes, pace(minutes))).collect();
        if let Some(minutes) = form.pick(words.say(WATCH), words.say(WATCH_HINT), &paces, now) {
            let minutes = (minutes > 0).then_some(minutes);
            form.orders.push(head::put(here, json!({ "watchMinutes": minutes })));
        }
        morning(form, here);
    });
}

/// When its brief comes, if it does.
fn morning(form: &mut Form, here: &Here) {
    let words = form.view.set.words;
    let of = |builtin| here.known.routines.iter().find(|one| one.agent_id == here.profile.id && one.builtin == builtin);
    let brief = of(Some(Builtin::Morning));
    let time = match brief.map(|brief| &brief.schedule) {
        Some(Schedule::Daily { time, .. }) => time,
        _ => NINE,
    };
    let on = brief.is_some_and(|brief| brief.enabled);
    let rect = form.line(words.say(MORNING), words.say(MORNING_HINT), 140.0);
    let places = beside(rect, &[80.0, 48.0]);
    let wanted = form.write(places[0], words.say(MORNING), time, Field { wide: 80.0, ..Field::default() });
    let flips = switch(form.ui, form.view.set, places[1].center(), words.say(MORNING), on);
    if wanted.is_none() && !flips {
        return;
    }
    let schedule =
        json!({ "kind": "daily", "time": wanted.as_deref().unwrap_or(time), "timezone": super::routines::zone() });
    let mut value = json!({ "schedule": schedule, "enabled": on != flips });
    if brief.is_none() {
        value["agentId"] = json!(here.profile.id);
        value["name"] = json!(MORNING.0);
        value["prompt"] = json!(BRIEF);
        value["builtin"] = json!("morning");
        value["apart"] = json!(true);
    }
    let (id, expected_revision) = (brief.map(|brief| brief.id), brief.map(|brief| brief.revision));
    form.orders.push(crate::app::Order::tell::<Save>(SaveParams {
        id,
        expected_revision,
        thread_id: None,
        value: head::fields(value),
    }));
}

#[test]
fn a_list_is_kept_in_english_and_what_the_core_refuses_is_said() {
    let french = Words::of("fr");
    assert_eq!(read(french, "Lire\n\n  pousser \nrelire  les tests"), ["read", "push", "relire les tests"]);
    assert_eq!(turned(french, "force-push", true), "force-push");
    assert_eq!(turned(french, "spend money", true), "dépenser");
    // As the core has it, and as a window wrote it before.
    let gone = "supprimer une conversation";
    assert_eq!(["delete a thread", "delete a conversation"].map(|rule| turned(french, rule, true)), [gone, gone]);
    assert_eq!(turned(Words::of("en"), "delete a thread", true), "delete a conversation");
    assert_eq!(read(french, gone), ["delete a thread"]);
    assert_eq!(proposed().never, ["force-push", "delete a thread", "read a password"]);
    assert_eq!(wrong(french, &["read".into(), "Read".into()]).unwrap(), french.fill(TWICE, "lire"));
    assert_eq!(wrong(french, &vec!["é".repeat(LONG); 1]), None);
    assert!(wrong(french, &["é".repeat(LONG + 1)]).is_some());
    let nine: Vec<_> = (0..9).map(|nth| nth.to_string()).collect();
    assert_eq!((wrong(french, &nine).is_some(), wrong(french, &nine[..8])), (true, None));
}
