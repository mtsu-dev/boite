//! What a mochi may do, and when it writes to its person.

use super::{Here, beside, head};
use crate::{
    form::{Field, Form, switch},
    texts::Text,
    words::Words,
};
use api::{
    mochis::{Notify, Rights},
    routines::{Builtin, Save, SaveParams, Schedule},
};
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
const PROPOSED: Text = Text(
    "read|search|prepare a fix or a draft|commit locally;push|merge|send a message or a mail|write to an outside service|touch a server|spend money;force-push|delete a conversation|read a password",
    "lire|chercher|préparer un correctif ou un brouillon|commiter en local;pousser|fusionner|envoyer un message ou un mail|écrire sur un service extérieur|toucher un serveur|dépenser;force-push|supprimer une conversation|lire un mot de passe",
);
const NO_RULES: Text =
    Text("No rules yet: it works as it always has.", "Aucune règle pour l'instant\u{a0}: il fait comme avant.");
const PROPOSE: Text = Text("Start from the proposed lists", "Partir des listes proposées");

const WRITES: Text = Text("When it writes to you", "Quand il vous écrit");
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

pub fn proposed(words: &Words) -> Rights {
    let mut lists = words.say(PROPOSED).split(';').map(|list| list.split('|').map(Into::into).collect());
    let mut next = || lists.next().unwrap_or_default();
    Rights { alone: next(), ask: next(), never: next() }
}

/// When it tells its person, as a card about it says it.
pub fn notifies(words: &Words, mode: &Value) -> String {
    let known = MODES.iter().find(|(known, _)| json!(known) == *mode);
    known.map_or_else(|| mode.to_string(), |(_, name)| words.say(*name).into())
}

/// The three lists, a rule per line. Gives them once one is another.
pub fn lists(form: &mut Form, rights: &Rights) -> Option<Rights> {
    let words = form.view.set.words;
    let mut changed = None;
    form.card(words.say(MAY), |form| {
        form.note(words.say(MAY_HINT), form.view.set.theme.muted);
        if *rights == Rights::default()
            && form.button(words.say(NO_RULES), "", words.say(PROPOSE), crate::sheet::Look::Outline)
        {
            changed = Some(proposed(words));
        }
        for (nth, (name, list)) in
            [(ALONE, &rights.alone), (ASKS, &rights.ask), (NEVER, &rights.never)].iter().enumerate()
        {
            let Some(written) = form.prose(words.say(*name), "", &list.join("\n"), words.say(A_LINE)) else {
                continue;
            };
            let lines = written.lines().map(str::trim).filter(|line| !line.is_empty()).map(Into::into).collect();
            let mut all = rights.clone();
            *[&mut all.alone, &mut all.ask, &mut all.never][nth] = lines;
            changed = Some(all);
        }
    });
    changed
}

pub fn rights(form: &mut Form, here: &Here) {
    let rights = here.profile.own.rights.clone().unwrap_or_default();
    if let Some(changed) = lists(form, &rights) {
        form.orders.push(head::put(here, json!({ "rights": changed })));
    }
}

pub fn writes(form: &mut Form, here: &Here) {
    let (words, own) = (form.view.set.words, &here.profile.own);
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
