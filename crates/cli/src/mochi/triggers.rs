//! `boite mochi trigger` and its kin: what wakes a mochi from outside, for the triggers that are its own.

use super::{json_of, own, whole};
use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    TriggerId,
    mochis::Snapshot,
    triggers::{Draft, Remove, Save, SaveParams, Source, Test, TestParams, Trigger, TriggerParams},
};
use serde::Deserialize;

/// What one is made of. An edit keeps what it leaves out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Typed {
    id: Option<String>,
    expected_revision: Option<u64>,
    name: Option<String>,
    prompt: Option<String>,
    source: Option<Source>,
    enabled: Option<bool>,
    cooldown_seconds: Option<u32>,
}

fn find(boite: &Boite, snapshot: Snapshot, id: &str) -> Result<Trigger> {
    let found = snapshot.triggers.into_iter().find(|trigger| trigger.id.to_string() == id);
    found.with_context(|| format!("{}: no trigger {id}; boite mochi triggers lists yours", boite.called))
}

async fn named(boite: &Boite) -> Result<TriggerId> {
    let id = boite.word(0, "a trigger id (boite mochi triggers lists them)")?;
    Ok(find(boite, own(boite).await?.1, id)?.id)
}

pub async fn list(boite: Boite) -> Result<Said> {
    whole(&own(&boite).await?.1.triggers)
}

/// Makes one, or changes the fields of one that are given.
pub async fn save(boite: Boite) -> Result<Said> {
    let typed: Typed = json_of(&boite)?;
    let (agent_id, snapshot) = own(&boite).await?;
    let known = typed.id.as_ref().map(|id| find(&boite, snapshot, id)).transpose()?;
    let (id, revision) = (known.as_ref().map(|known| known.id), known.as_ref().map(|known| known.revision));
    let base = match (known, &typed.name, &typed.prompt, typed.source.clone()) {
        (Some(known), ..) => known.own,
        (None, Some(name), Some(prompt), Some(source)) => {
            Draft { agent_id, name: name.clone(), prompt: prompt.clone(), enabled: true, cooldown_seconds: 60, source }
        }
        _ => bail!("mochi trigger needs name, prompt and source to create one, or the id of one to edit"),
    };
    let value = Draft {
        agent_id,
        name: typed.name.unwrap_or(base.name),
        prompt: typed.prompt.unwrap_or(base.prompt),
        enabled: typed.enabled.unwrap_or(base.enabled),
        cooldown_seconds: typed.cooldown_seconds.unwrap_or(base.cooldown_seconds),
        source: typed.source.unwrap_or(base.source),
    };
    let expected_revision = revision.map(|revision| typed.expected_revision.unwrap_or(revision));
    let asked = SaveParams { id, expected_revision, value, thread_id: Some(boite.thread()?) };
    whole(&boite.call::<Save>(asked).await?.trigger)
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let asked = TriggerParams { trigger_id: named(&boite).await?, thread_id: Some(boite.thread()?) };
    whole(&boite.call::<Remove>(asked).await?)
}

pub async fn test(boite: Boite) -> Result<Said> {
    let (trigger_id, thread_id) = (named(&boite).await?, Some(boite.thread()?));
    whole(&boite.call::<Test>(TestParams { trigger_id, request_id: boite.request_id(), thread_id }).await?)
}
