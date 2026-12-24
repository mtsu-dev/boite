//! `boite mochi mail`: how a mochi comes to read mail, one step after the other, each after its person agreed.

use super::{own, whole};
use crate::boite::{Boite, Said};
use anyhow::{Context, Result, anyhow, bail};
use api::{
    MailboxId,
    mails::{
        AccessParams, AskAccess, ClientParams, Disconnect, DisconnectParams, Filter, GiveClient, Models, ModelsParams,
        PlanParams, ProposePlan, Sorter,
    },
};
use boite_core::typed;
use serde::Deserialize;
use serde_json::Value;

const PLAN: &str = "mochi mail plan needs a JSON object: name, prompt, filter (all or no-bulk), optional \
    cooldownSeconds and triage (one of boite mochi mail models)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Typed {
    name: String,
    prompt: String,
    filter: Filter,
    cooldown_seconds: Option<u32>,
    triage: Option<Sorter>,
}

pub async fn list(boite: Boite) -> Result<Said> {
    if boite.args.words.first().is_some_and(|word| word != "list") {
        bail!("mochi mail expects list, models, plan, client, connect or disconnect; boite mochi mail help lists them");
    }
    boite.no_more_than(1)?;
    whole(&own(&boite).await?.1.mailboxes)
}

pub async fn models(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let asked = ModelsParams { thread_id: Some(boite.thread()?), agent_id: None };
    whole(&boite.call::<Models>(asked).await?.models)
}

pub async fn plan(boite: Boite) -> Result<Said> {
    own(&boite).await?;
    let typed = serde_json::from_str::<Value>(&boite.args.words.join(" ")).ok().filter(Value::is_object);
    let Typed { name, prompt, filter, cooldown_seconds, triage } =
        typed::read(&typed.context(PLAN)?).map_err(|why| match why.starts_with("triage") {
            true => anyhow!("{why}; boite mochi mail models lists them"),
            false => anyhow!(why),
        })?;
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
    whole(&boite.call::<Disconnect>(asked).await?)
}
