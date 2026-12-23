//! `boite mochi mail`: how a mochi comes to read mail, one step after the other, each after its person agreed.

use super::{triggers::own, whole};
use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    MailboxId,
    mails::{
        AccessParams, AskAccess, ClientParams, Disconnect, DisconnectParams, Filter, GiveClient, Models, ModelsParams,
        PlanParams, ProposePlan, Sorter,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Typed {
    name: String,
    prompt: String,
    filter: Filter,
    cooldown_seconds: Option<u32>,
    triage: Option<Sorter>,
}

/// A line of JSON for each, as its fields go into the next command.
fn each<T: Serialize>(all: &[T], none: &str) -> Result<Said> {
    let lines = all.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
    Said::new(if lines.is_empty() { vec![none.into()] } else { lines }, &all)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if boite.args.words.first().is_some_and(|word| word != "list") {
        bail!("mochi mail expects list, models, plan, client, connect or disconnect; boite mochi mail help lists them");
    }
    boite.no_more_than(1)?;
    each(&own(&boite).await?.1.mailboxes, "no mailbox")
}

pub async fn models(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let asked = ModelsParams { thread_id: Some(boite.thread()?), agent_id: None };
    each(&boite.call::<Models>(asked).await?.models, "no model")
}

pub async fn plan(boite: Boite) -> Result<Said> {
    const FIELDS: &str = "a JSON object: name, prompt, filter (all or no-bulk), and if wanted cooldownSeconds and triage (one of boite mochi mail models)";
    let typed = boite.rest(0, FIELDS)?;
    let Typed { name, prompt, filter, cooldown_seconds, triage } =
        serde_json::from_str(&typed).with_context(|| format!("this needs {FIELDS}"))?;
    let thread_id = boite.thread()?;
    let asked = PlanParams { thread_id, name, prompt, filter, cooldown_seconds, triage };
    whole(&boite.call::<ProposePlan>(asked).await?)
}

fn mailbox(boite: &Boite) -> Result<MailboxId> {
    let id = boite.word(0, "a mailbox id (boite mochi mail lists them)")?;
    id.parse().map_err(anyhow::Error::msg)
}

pub async fn client(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let (thread_id, download_id) = (Some(boite.thread()?), boite.args.words.get(1).cloned());
    let asked = ClientParams { thread_id, mailbox_id: mailbox(&boite)?, download_id, client: None };
    whole(&boite.call::<GiveClient>(asked).await?)
}

pub async fn connect(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let asked = AccessParams { thread_id: boite.thread()?, mailbox_id: mailbox(&boite)? };
    whole(&boite.call::<AskAccess>(asked).await?)
}

pub async fn disconnect(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let asked = DisconnectParams { mailbox_id: mailbox(&boite)?, thread_id: Some(boite.thread()?) };
    whole(&boite.call::<Disconnect>(asked).await?.mailbox)
}
