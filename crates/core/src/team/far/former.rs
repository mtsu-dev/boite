//! What the core before this one kept of children on other machines, and of those that it had for them.

use super::{Away, Guest, checked, cut, next, wire::State};
use crate::{error::Result, store::Tx};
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

/// Takes over the children elsewhere of a conversation, and its parent if it is itself such a child. If there is a reason
/// `why`, this core does not follow them any further. One that nobody saw start, or that is put away, has nothing to tell;
/// a step of a workflow is over with that.
pub fn take_over(
    tx: &mut Tx,
    id: ThreadId,
    children: Vec<Child>,
    parent: Option<Parent>,
    why: Option<&str>,
) -> Result<()> {
    for it in children.into_iter().filter(|child| !child.retired && !child.workflow) {
        let Some(child) = it.child_id else { continue };
        let now = |state| match why {
            Some(why) => cut(tx.now, state, why),
            None => Ok(state),
        };
        let state = it.state.map(|state| checked(&it.machine, id, child, now(state)?));
        tx.put(&Away {
            id: format!("{id}:{}", it.request_id),
            parent: id,
            request: it.request_id,
            print: it.fingerprint,
            machine: it.core_id,
            name: it.machine,
            child: Some(child),
            task: it.task,
            title: it.title,
            profile: it.profile_id,
            state: state.and_then(Result::ok),
            at: it.at,
            made: it.created_at,
            seq: 0,
            stop: None,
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
