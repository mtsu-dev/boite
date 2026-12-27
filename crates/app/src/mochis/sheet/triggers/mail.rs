//! The mailbox of a trigger: how its sign-in stands, what Gmail withheld and what the sorting model set aside.

use crate::{
    app::Order,
    facts::Mark,
    form::Form,
    mochis::Here,
    pages::policy::lock,
    sheet::Look,
    texts::{CONNECT, RECONNECT, Text},
    theme::icon,
    words::Words,
};
use api::{
    MailboxId, MochiId, Time, TriggerId,
    mails::{Access, Connect, ConnectParams, Mailbox, Pasted, SetAside, Sorter, Withheld},
    mcp::{Connectors, ConnectorsParams},
    policy::Rule,
    triggers::{Source, Trigger},
};
use chrono::DateTime;

pub const SORTED_BY: Text = Text("sorted by {}", "tri par {}");
pub const NOT_YET: Text = Text("Not connected yet", "Pas encore connectée");
const WAITING: Text = Text(
    "Mailbox not connected: no mail wakes the mochi.",
    "Boîte non connectée\u{a0}: aucun mail ne réveille le mochi.",
);
pub const LOST: Text = Text(
    "The Gmail connector lost its access: reconnect it, here or in MCP Servers.",
    "Le connecteur Gmail a perdu l'accès à cette boîte. Reconnectez-le ici ou dans Serveurs MCP.",
);
const WITHHELD: Text = Text("Withheld by Gmail, never read: {}", "Mails masqués par Gmail, jamais lus\u{a0}: {}");
const ASIDE: Text = Text("Set aside by the sort ({})", "Écarté par le tri ({})");
const NO_SUBJECT: Text = Text("(no subject)", "(sans objet)");

/// A sign-in that a person began here, for one of the triggers or for the one that is new.
pub struct Going {
    of: Option<TriggerId>,
    mark: Mark,
}

pub fn of<'a>(here: &Here<'a>, source: &Source) -> Option<&'a Mailbox> {
    let Source::Mail { mailbox_id, .. } = source else { return None };
    here.known.mailboxes.iter().find(|mailbox| mailbox.id == *mailbox_id)
}

pub const fn sorter(source: &Source) -> Option<&Sorter> {
    match source {
        Source::Mail { triage, .. } => triage.as_ref(),
        _ => None,
    }
}

/// The server it is read through, and how it stands there.
pub fn label(words: &Words, mailbox: Option<&Mailbox>) -> String {
    let Some((mailbox, name)) = mailbox.and_then(|mailbox| Some((mailbox, mailbox.connector.as_ref()?))) else {
        return words.say(NOT_YET).into();
    };
    let said = match mailbox.status {
        Access::Connected => Text("{}, read-only", "{}, en lecture seule"),
        Access::Waiting => Text("{}, not connected", "{}, non connectée"),
        Access::Lost => Text("{}, access lost", "{}, accès perdu"),
    };
    words.fill(said, name)
}

pub fn is_down(mailbox: Option<&Mailbox>) -> bool {
    mailbox.is_none_or(|mailbox| mailbox.status != Access::Connected)
}

fn is_lost(mailbox: Option<&Mailbox>) -> bool {
    mailbox.is_some_and(|mailbox| mailbox.status == Access::Lost)
}

pub fn why(mailbox: Option<&Mailbox>) -> Text {
    if is_lost(mailbox) { LOST } else { WAITING }
}

/// What the button that signs in says.
pub fn does(mailbox: Option<&Mailbox>) -> Text {
    if is_lost(mailbox) { RECONNECT } else { CONNECT }
}

/// Begins the sign-in, with the client of the person when they pasted one.
pub fn begin(
    form: &mut Form,
    (of, mochi): (Option<TriggerId>, MochiId),
    mailbox: Option<MailboxId>,
    client: Option<Pasted>,
) -> Going {
    let mark = Mark::next();
    let agent_id = mailbox.is_none().then_some(mochi);
    form.orders.push(Order::learn_to::<Connect>(mark, ConnectParams { mailbox_id: mailbox, agent_id, client }));
    Going { of, mark }
}

/// What the core answered to it: the mailbox, or why the sign-in did not begin. The page of Google opens here, once.
pub fn heard(
    form: &mut Form,
    going: &mut Option<Going>,
    mochi: MochiId,
) -> Option<(Option<TriggerId>, Result<MailboxId, String>)> {
    let facts = &form.view.store.facts;
    let answer = match facts.to::<Connect>(going.as_ref()?.mark)? {
        Ok(connecting) => {
            let page = connecting.url.as_ref().filter(|url| url.starts_with("http"));
            form.orders.extend(page.map(|url| Order::Visit(url.clone())));
            Ok(connecting.mailbox.id)
        }
        Err(why) => Err(why.to_string()),
    };
    // Where the sign-in of its server stands, which says the address that a client has to name.
    form.orders.push(Order::learn::<Connectors>(ConnectorsParams { agent_id: mochi.to_string() }));
    Some((going.take()?.of, answer))
}

/// The way back to its mails from the line of the trigger.
pub fn button(
    form: &mut Form,
    (left, middle): (&mut f32, f32),
    mailbox: Option<&Mailbox>,
    trigger: &Trigger,
    going: &mut Option<Going>,
) {
    let words = form.view.set.words;
    let why = lock(&form.view, &[Rule::MailTriggers, Rule::Mcp]);
    let pressed = form.start(left, middle, (Some(icon::OUT), words.say(does(mailbox))), Look::Primary);
    if let Some(why) = why {
        pressed.on_hover_text(&why);
        crate::tip::lock(form.ui, form.view.set, egui::pos2(*left - 4.0, middle), &why);
        *left += crate::tip::ROOM;
    } else if pressed.clicked() && going.is_none() {
        let whose = (Some(trigger.id), trigger.own.agent_id);
        *going = Some(begin(form, whose, mailbox.map(|mailbox| mailbox.id), None));
    }
}

/// The mails that did not reach the mochi, and why.
pub fn kept(form: &mut Form, trigger: &Trigger, mailbox: &Mailbox) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    if let Some(withheld) = mailbox.withheld.as_ref().filter(|_| mailbox.status == Access::Connected) {
        form.remark(&told(words, withheld), theme.muted);
    }
    let own: Vec<_> = mailbox.set_aside.iter().rev().filter(|mail| mail.trigger_id == trigger.id).collect();
    if own.is_empty() || !form.unfold_as("aside", &words.fill(ASIDE, own.len())) {
        return;
    }
    for mail in own {
        form.part(&mail.id, true, |form| aside(form, mail));
    }
}

fn aside(form: &mut Form, mail: &SetAside) {
    let words = form.view.set.words;
    let subject = if mail.subject.is_empty() { words.say(NO_SUBJECT) } else { &mail.subject };
    let date = DateTime::parse_from_rfc3339(&mail.date).map(|date| words.moment(Time(date.timestamp_millis())));
    let from = [mail.from.clone(), date.unwrap_or_else(|_| mail.date.clone())].join(" · ");
    form.told(subject, &from, &mail.reason, 0.0);
}

fn told(words: &Words, withheld: &Withheld) -> String {
    let reason = |(reason, count): (&String, &usize)| {
        let said = words.say(match &**reason {
            "SUSPICIOUS_SENDER" => Text("suspicious sender", "expéditeur suspect"),
            "SUSPICIOUS_CONTENT" => Text("suspicious content", "contenu suspect"),
            "PROMPT_INJECTION_SUSPECTED" => Text("suspected prompt injection", "suspicion d'injection de consigne"),
            "CONFIDENTIAL" => Text("confidential", "confidentiel"),
            "ENCRYPTED" => Text("encrypted", "chiffré"),
            "DATA_PROTECTION_POLICY" => Text("data protection policy", "politique de protection des données"),
            _ => Text("no reason given", "aucune raison indiquée"),
        });
        format!("{said} {count}")
    };
    let reasons = withheld.reasons.iter().map(reason).collect::<Vec<_>>().join(", ");
    let all = words.fill(WITHHELD, withheld.count);
    if reasons.is_empty() { all } else { format!("{all} ({reasons})") }
}
