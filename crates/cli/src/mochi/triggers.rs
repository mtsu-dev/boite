//! `boite mochi trigger` and its kin: what wakes a mochi from outside, for the triggers that are its own.

use super::whole;
use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    MochiId, TriggerId,
    mochis::{self, GetParams, Snapshot},
    triggers::{Draft, Remove, Save, SaveParams, Source, Test, TestParams, Trigger, TriggerParams},
};
use serde::Deserialize;

/// What one is made of. An edit keeps what it leaves out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Typed {
    id: Option<TriggerId>,
    expected_revision: Option<u64>,
    name: Option<String>,
    prompt: Option<String>,
    source: Option<Source>,
    enabled: Option<bool>,
    cooldown_seconds: Option<u32>,
}

/// The mochi that asks, and what is known of it alone.
pub async fn own(boite: &Boite) -> Result<(MochiId, Snapshot)> {
    let asked = GetParams { thread_id: Some(boite.thread()?), ..GetParams::default() };
    let snapshot = boite.call::<mochis::Get>(asked).await?;
    let id = snapshot.profiles.first().context("this thread is no mochi")?.id;
    Ok((id, snapshot))
}

async fn named(boite: &Boite) -> Result<Trigger> {
    boite.no_more_than(1)?;
    find(own(boite).await?.1, boite.word(0, "a trigger id (boite mochi triggers lists them)")?)
}

fn find(snapshot: Snapshot, id: &str) -> Result<Trigger> {
    let found = snapshot.triggers.into_iter().find(|trigger| trigger.id.to_string() == id);
    found.with_context(|| format!("no trigger {id}; boite mochi triggers lists yours"))
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let triggers = own(&boite).await?.1.triggers;
    let lines = triggers.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
    Said::new(if lines.is_empty() { vec!["no trigger".into()] } else { lines }, &triggers)
}

/// Makes one, or changes the fields of one that are given.
pub async fn save(boite: Boite) -> Result<Said> {
    let typed = boite.rest(0, "a JSON object")?;
    let typed: Typed = serde_json::from_str(&typed).context("this needs a JSON object that is a trigger")?;
    let (agent_id, snapshot) = own(&boite).await?;
    let known = typed.id.map(|id| find(snapshot, &id.to_string())).transpose()?;
    let revision = known.as_ref().map(|known| known.revision);
    let base = match (known, &typed.name, &typed.prompt, typed.source.clone()) {
        (Some(known), ..) => known.own,
        (None, Some(name), Some(prompt), Some(source)) => {
            Draft { agent_id, name: name.clone(), prompt: prompt.clone(), enabled: true, cooldown_seconds: 60, source }
        }
        _ => bail!("this needs name, prompt and source to make a trigger, or the id of one to change"),
    };
    let value = Draft {
        agent_id,
        name: typed.name.unwrap_or(base.name),
        prompt: typed.prompt.unwrap_or(base.prompt),
        enabled: typed.enabled.unwrap_or(base.enabled),
        cooldown_seconds: typed.cooldown_seconds.unwrap_or(base.cooldown_seconds),
        source: typed.source.unwrap_or(base.source),
    };
    let expected_revision = typed.expected_revision.or(revision);
    let asked = SaveParams { id: typed.id, expected_revision, value, thread_id: Some(boite.thread()?) };
    whole(&boite.call::<Save>(asked).await?.trigger)
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let asked = TriggerParams { trigger_id: named(&boite).await?.id, thread_id: Some(boite.thread()?) };
    Said::new(["removed".into()], &boite.call::<Remove>(asked).await?)
}

pub async fn test(boite: Boite) -> Result<Said> {
    let (trigger_id, thread_id) = (named(&boite).await?.id, Some(boite.thread()?));
    whole(&boite.call::<Test>(TestParams { trigger_id, request_id: boite.request_id(), thread_id }).await?)
}
