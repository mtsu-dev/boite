//! The two cards of a mailbox. That of a plan says what a mochi will make, as the core understood it, and its Go covers
//! each step of it once. That of the access has a button that opens the page of Google.

use super::{
    asks_for_itself,
    connector::{self, client_of},
    is_of, sort,
};
use crate::{
    asks::{self, Draw},
    error::{Error, Result},
    mcp::gmail::{self, Entry, SCOPE},
    mochis::{Mochi, decisions, triggers::of_field, words::text},
    policy,
    store::{Db, Document, Tx},
    words::short,
};
use api::{
    MailboxId, QuestionId, Time,
    mails::{
        Access, AccessAsk, AccessAsked, AccessParams, AskAccess, Client, Connector, Filter, Mailbox, Plan, PlanParams,
        Planned, ProposePlan, Proposed, Provider,
    },
    policy::Rule,
    questions::{DecisionAsk, QuestionAnswer, QuestionOption},
    triggers::{Draft, Source, Trigger},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeSet, time::Duration};

/// How long a Go is good for.
const GOOD: Duration = Duration::from_secs(7 * 24 * 3_600);
const NOT_DONE: &str = "Nothing else in your Google account; no mail sent, deleted or changed";

/// What a Go covers, each once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Step {
    Client,
    Access,
    Trigger,
}

/// The last Go for a mailbox.
#[derive(Default, Serialize, Deserialize)]
struct Last(Option<Go>);

#[derive(Serialize, Deserialize)]
pub struct Go {
    question: QuestionId,
    pub plan: Plan,
    at: Time,
    spent: BTreeSet<Step>,
}

impl Document for Last {
    const NAME: &'static str = "mail-go";
    type Id = MailboxId;
}

pub fn said_go(tx: &mut Tx, question: QuestionId, plan: &Plan) -> Result<()> {
    let go = Go { question, plan: plan.clone(), at: tx.now, spent: BTreeSet::new() };
    Last(Some(go)).put(tx, plan.mailbox_id)
}

fn last(db: &Db, mailbox: MailboxId, now: Time) -> Result<Option<Go>> {
    Ok(Last::of(db, mailbox)?.0.filter(|go| go.at + GOOD > now))
}

/// The Go that still covers a step.
pub fn covers(db: &Db, mailbox: MailboxId, step: Step, now: Time) -> Result<Option<Go>> {
    Ok(last(db, mailbox, now)?.filter(|go| !go.spent.contains(&step)))
}

pub fn spend(tx: &mut Tx, mailbox: MailboxId, step: Step) -> Result<()> {
    let mut last = Last::of(tx, mailbox)?;
    if let Some(go) = &mut last.0 {
        go.spent.insert(step);
    }
    last.put(tx, mailbox)
}

pub fn forget(tx: &mut Tx, mailbox: MailboxId) -> Result<()> {
    Last::forget(tx, mailbox)
}

pub fn plan(tx: &mut Tx, asked: PlanParams) -> Result<Proposed> {
    policy::check(Rule::Mcp)?;
    let mochi = asks_for_itself(tx, asked.thread_id, <ProposePlan as api::Method>::NAME)?;
    let trigger = Planned {
        name: text("name", &asked.name, 80, true)?,
        prompt: text("prompt", &asked.prompt, 4_000, true)?,
        filter: asked.filter,
        cooldown_seconds: asked.cooldown_seconds.unwrap_or(60),
        triage: asked.triage,
    };
    if !(1..=86_400).contains(&trigger.cooldown_seconds) {
        return Err(Error::Invalid("cooldownSeconds: expected 1 to 86400".into()));
    }
    let sorter = trigger.triage.as_ref().map(|triage| sort::check(tx, &mochi, triage, "triage")).transpose()?;
    let mailbox = connector::for_plan(tx, &mochi)?;
    let server = gmail::choose(tx.app, tx, mailbox.server_id.as_ref())?;
    let connected = server.as_ref().is_some_and(|server| gmail::entry(tx.app, server) == Entry::Open);
    let client = client_of(tx.app, server.as_ref());
    let plan = Plan {
        provider: Provider::Google,
        client,
        mailbox_id: mailbox.id,
        scope: SCOPE.into(),
        trigger,
        triage_name: sorter.map(|model| model.name),
        connector: server.map(|server| Connector { name: server.name, connected }),
    };
    let decision = DecisionAsk { lines: lines(&plan), not_done: NOT_DONE.into(), review: None, mail: Some(plan) };
    let question_id = decisions::draw(tx, asked.thread_id, "Set up a Mail trigger", decision)?;
    Ok(Proposed { question_id, mailbox, client })
}

fn lines(plan: &Plan) -> Vec<String> {
    let Plan { trigger, connector, .. } = plan;
    let client = match plan.client {
        Client::Create => {
            "In your Google account: a Google Cloud project with the Gmail and Gmail MCP APIs on, and a Web OAuth client for an AI agent in Personal mode, made in Boite's browser under Google's terms"
        }
        Client::Existing => {
            "The Google OAuth client the Gmail connector already holds: nothing new in your Google account"
        }
    };
    const READS: &str = "read-only (gmail.readonly): no sending, no deleting, no labels";
    let server = connector.as_ref().map_or_else(
        || format!("Gmail in MCP Servers, off for your conversations; {READS}"),
        |connector| format!("Your Gmail connector \"{}\", {READS}", short(&connector.name, 60)),
    );
    let whose = if connector.as_ref().is_some_and(|connector| connector.connected) {
        "Mailbox: the Google account it is signed in to, already connected"
    } else {
        "Mailbox: the Google account you pick on Google's page, from the card that follows"
    };
    let which = match trigger.filter {
        Filter::All => "every mail but spam, trash, drafts and what the mailbox sends",
        Filter::NoBulk => "every mail but Gmail's Promotions, spam, trash, drafts and what the mailbox sends",
    };
    let pace = match trigger.cooldown_seconds {
        seconds if seconds % 3_600 == 0 => format!("{} h", seconds / 3_600),
        seconds if seconds % 60 == 0 => format!("{} min", seconds / 60),
        seconds => format!("{seconds} s"),
    };
    let what = format!("Mail trigger \"{}\": {which}, at most one wake every {pace}", short(&trigger.name, 60));
    let length = trigger.prompt.chars().count();
    let prompt = format!("Its prompt ({length} characters): \"{}\"", short(&trigger.prompt, 140));
    let sorting = match &trigger.triage {
        None => "No sorting: each mail wakes the mochi".into(),
        Some(sorter) => format!(
            "Sorting by {}: each mail is read alone first; in doubt or on failure, it wakes the mochi. Mails set aside are listed and told at its next wake; sorts count in its budget",
            short(plan.triage_name.as_ref().unwrap_or(&sorter.model), 30)
        ),
    };
    vec![client.into(), server, whose.into(), short(&what, 200), prompt, sorting]
}

/// Asks its person to sign in. A Go whose card showed that somebody is signed in already is enough, once.
pub fn ask_access(tx: &mut Tx, asked: AccessParams) -> Result<AccessAsked> {
    policy::check(Rule::Mcp)?;
    let mochi = asks_for_itself(tx, asked.thread_id, <AskAccess as api::Method>::NAME)?;
    let mailbox = tx.get::<Mailbox>(asked.mailbox_id)?;
    super::refuse_other(&mailbox, &mochi)?;
    let id = mailbox.id;
    let wrong = |why: String| Err(Error::Because(why, json!({ "field": "mailboxId" })));
    if mailbox.status == Access::Connected {
        let through = mailbox.connector.as_deref().unwrap_or("its Gmail connector");
        return wrong(format!("mailbox {id} is connected through {through}; there is nothing to ask"));
    }
    let is_known = mailbox.connected_at.is_some() || connector::has_trigger(tx, &mailbox)?;
    if !is_known && last(tx, id, tx.now)?.is_none() {
        let why = "ask for access after the user answered Go on your plan card (boite mochi mail plan), or to connect again a mailbox that was connected";
        return wrong(format!("agents.mail.access: {why}"));
    }
    let server = gmail::choose(tx.app, tx, mailbox.server_id.as_ref())?;
    let Some(server) = server.filter(|server| client_of(tx.app, Some(server)) == Client::Existing) else {
        return wrong(format!(
            "mailbox {id}: the Gmail connector holds no OAuth client yet: create it in Google's console and hand the downloaded file over with boite mochi mail client {id} <download-id>"
        ));
    };
    let mailbox = connector::link(tx, id, &server)?;
    let was_open = |go: &Go| go.plan.connector.as_ref().is_some_and(|connector| connector.connected);
    let go = covers(tx, id, Step::Access, tx.now)?;
    if go.as_ref().is_some_and(was_open) && gmail::entry(tx.app, &server) == Entry::Open {
        spend(tx, id, Step::Access)?;
        return Ok(AccessAsked { question_id: None, mailbox: connector::connected(tx, id, &server)? });
    }
    if let Some(open) = card_of(tx, id)? {
        let why = format!("the access card for this mailbox is still open ({open}); wait for the user");
        return Err(Error::Because(why, json!({ "field": "mailboxId", "questionId": open })));
    }
    let later = QuestionOption { id: "later".into(), label: "Not now".into(), description: None };
    let mail_access = AccessAsk { agent_id: mochi.profile.id, mailbox_id: id, provider: mailbox.provider };
    let card = Draw {
        text: "Connect your mailbox".into(),
        options: vec![later],
        mail_access: Some(mail_access),
        ..Draw::default()
    };
    Ok(AccessAsked { question_id: Some(asks::draw(tx, asked.thread_id, card)?), mailbox })
}

/// The card of a mailbox that waits for its person.
pub fn card_of(db: &Db, mailbox: MailboxId) -> Result<Option<QuestionId>> {
    let open = asks::questions(db, None)?;
    let is_it = |asked: &api::questions::Question| asked.mail_access.is_some_and(|access| access.mailbox_id == mailbox);
    Ok(open.into_iter().find(is_it).map(|asked| asked.id))
}

/// What its person made of the card, for the mochi.
pub fn accessed(answer: &QuestionAnswer) -> String {
    if answer.option_ids == ["connected"] {
        let through = answer.value.as_ref().and_then(|name| name.as_str()).unwrap_or("the Gmail connector");
        return format!(
            "Connected through {through}. Boite reads the mailbox read-only from now on; mails that arrived before are not delivered."
        );
    }
    "Not now: the mailbox stays unconnected. Ask again only when the user says so.".into()
}

/// Whether a trigger may read what it says. A mochi makes one as the Go says it, once.
pub fn may_save(tx: &mut Tx, own: &Draft, before: Option<&Trigger>, by_mochi: bool) -> Result<()> {
    let Source::Mail { mailbox_id, filter, triage } = &own.source else { return Ok(()) };
    let mochi = tx.get::<Mochi>(own.agent_id)?;
    if !is_of(tx, *mailbox_id, own.agent_id)? {
        let why = format!("expected a mailbox of {}; connect one first", mochi.name());
        return Err(of_field("source.mailboxId", &why));
    }
    if let Some(triage) = triage {
        sort::check(tx, &mochi, triage, "source.triage")?;
    }
    let was = before.and_then(|before| connector::mailbox_of(&before.own.source));
    if !by_mochi || was == Some(*mailbox_id) {
        return Ok(());
    }
    let Some(go) = covers(tx, *mailbox_id, Step::Trigger, tx.now)? else {
        let why = "source.kind: a mochi creates a Mail trigger only after the user answered Go on its plan card (boite mochi mail plan), once per Go, whatever its Alone list says";
        return Err(Error::Because(why.into(), json!({ "field": "source", "floor": "mail-trigger" })));
    };
    let Planned { name, prompt, cooldown_seconds, .. } = &go.plan.trigger;
    let is_same = *name == own.name
        && *prompt == own.prompt
        && *cooldown_seconds == own.cooldown_seconds
        && go.plan.trigger.filter == *filter
        && go.plan.trigger.triage == *triage;
    if !is_same {
        let why = format!(
            "trigger: the Go on {} covers the trigger \"{name}\" with exactly the prompt, filter, sort and cooldown its card showed; create that one, or ask with a new plan card",
            go.question
        );
        let data = json!({ "field": "value", "floor": "mail-trigger", "questionId": go.question });
        return Err(Error::Because(why, data));
    }
    spend(tx, *mailbox_id, Step::Trigger)
}
