//! What the core before this one kept of children on other machines, and of those that it had for them.

pub use super::wire::Stop;

use super::{Away, Guest, Halt, checked, cut, next, wire::State};
use crate::{
    error::Result,
    group,
    store::{Row, Tx},
};
use api::{ThreadId, Time};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    core_id: String,
    machine: String,
    child_id: Option<ThreadId>,
    request_id: String,
    fingerprint: String,
    task: String,
    profile_id: String,
    title: String,
    state: Option<State>,
    at: i64,
    created_at: Time,
    #[serde(default)]
    retired: bool,
    /// It was stopped before its machine said that it is there.
    #[serde(default)]
    stopping: bool,
    #[serde(default)]
    workflow: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parent {
    core_id: String,
    machine: String,
    parent_id: ThreadId,
    title: String,
    project_id: String,
    project: String,
    request_id: String,
    fingerprint: String,
    at: i64,
    #[serde(default)]
    stop: Option<i64>,
    #[serde(default)]
    mochi: bool,
}

/// A stop that its machine does not know of yet. The conversation that asked for it may come in long after this, or be
/// gone for good.
pub fn stopped(tx: &mut Tx, machine: &str, stop: Stop) -> Result<()> {
    let Stop { parent_id: parent, child_id: child, seq, silent, retire, .. } = stop;
    let before = super::of(tx, parent, child)?;
    let stop = match before.as_ref().and_then(|before| before.stop) {
        Some(before) => {
            Halt { seq: seq.max(before.seq), silent: silent && before.silent, retire: retire || before.retire }
        }
        None => Halt { seq, silent, retire },
    };
    // One that is known here since the last look goes on under its name.
    if let Some(before) = before {
        tx.put(&Away { seq: stop.seq.max(before.seq), stop: Some(stop), ..before })?;
        return group::call(tx, machine);
    }
    tx.put(&Away {
        id: format!("{parent}:{child}"),
        parent,
        request: String::new(),
        print: String::new(),
        machine: machine.into(),
        name: group::member(tx, machine).map(|member| member.card.name).unwrap_or_default(),
        child: Some(child),
        task: String::new(),
        title: String::new(),
        profile: String::new(),
        state: None,
        at: 0,
        made: tx.now,
        seq: stop.seq,
        work: None,
        stop: Some(stop),
    })?;
    group::call(tx, machine)
}

/// Takes over the children elsewhere of a conversation, and its parent if it is itself such a child. If there is a reason
/// `why`, this core does not follow them any further. One that is put away has nothing to tell, and a step of a workflow
/// is over with that: they stay for as long as their machine has yet to hear of a [stop](stopped).
pub fn take_over(
    tx: &mut Tx,
    id: ThreadId,
    children: Vec<Child>,
    parent: Option<Parent>,
    why: Option<&str>,
) -> Result<()> {
    for it in children {
        let mut stop = None;
        if let Some(before) = it.child_id.map(|child| super::of(tx, id, child)).transpose()?.flatten() {
            tx.remove::<Away>(before.id())?;
            stop = before.stop;
        }
        // Nobody saw it start: it may have, and is asked for.
        if it.child_id.is_none() {
            if why.is_some() {
                continue;
            }
            let halt = Halt { seq: tx.now.0, silent: true, retire: it.retired };
            stop = (it.retired || it.stopping).then_some(halt);
            group::call(tx, &it.core_id)?;
        }
        if stop.is_none() && (it.retired || it.workflow) {
            continue;
        }
        let now = |state| match why {
            Some(why) => cut(tx.now, state, why),
            None => Ok(state),
        };
        let state = it.child_id.zip(it.state).map(|(child, state)| checked(&it.machine, id, child, now(state)?));
        tx.put(&Away {
            id: format!("{id}:{}", it.request_id),
            parent: id,
            request: it.request_id,
            print: it.fingerprint,
            machine: it.core_id,
            name: it.machine,
            child: it.child_id,
            task: it.task,
            title: it.title,
            profile: it.profile_id,
            state: state.and_then(Result::ok),
            at: it.at,
            made: it.created_at,
            seq: stop.map_or(0, |stop| stop.seq),
            stop,
            work: None,
        })?;
    }
    let Some(it) = parent else { return crate::team::count(tx, id) };
    // Its parent is to hear how it stands now, if this machine still is the one it knows.
    tx.put(&Guest {
        id,
        parent: it.parent_id,
        request: it.request_id,
        print: it.fingerprint,
        machine: it.core_id,
        name: it.machine,
        title: it.title,
        project_id: it.project_id,
        project: it.project,
        stop: it.stop.unwrap_or_default(),
        silent: None,
        at: next(tx.now, it.at),
        told: it.at,
        gone: false,
        workflow: false,
        ended: None,
        mochi: it.mochi,
    })
}
