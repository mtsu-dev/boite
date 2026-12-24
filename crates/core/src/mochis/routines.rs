//! What a mochi does regularly. A routine that is due is a [fact](super::wakes) like another, whose text is its prompt.

mod again;
mod due;

pub use again::{again, changed};
pub use due::{due, ended, let_go, looked, missed, run, start};

use super::{Mochi, apart, called, facts, schedule, settings, words::text};
use crate::{
    Caller,
    error::{Error, Result, refuse},
    store::{Db, Row, Tx},
    timers::{self, Timer},
};
use api::{
    MochiId, Removed, RoutineId, Time,
    mochis::Who,
    routines::{Builtin, Routine, RoutineParams, SaveParams, Schedule},
    threads::{PermissionMode, Thread},
};
use serde_json::{Map, Value, json};
use std::time::Duration;

pub const MOST: usize = 50;
/// One that ran on its only date is shown for a while.
const SPENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MORNING_TIME: &str = "09:00";
const MORNING: &str = "Morning brief: at most three short lines, in the user's language. \"For you\": start with overdue items, deadlines today, decisions and blockers. \"Moved\": what changed since yesterday on your desk and in projects named in your instructions or by the user (pull requests, threads, CI), from `boite threads` and your desk. \"I suggest\": one action. Check what you name. If nothing waits and nothing moved, reply with only `[quiet] <what you checked>`.";

impl Row for Routine {
    const TABLE: &'static str = "routines";
    const NAME: &'static str = "routine";
    type Id = RoutineId;

    fn id(&self) -> RoutineId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

pub fn of(db: &Db, mochi: MochiId) -> Result<Vec<Routine>> {
    db.rows("WHERE mochi = ?1 ORDER BY rowid", [mochi])
}

/// Whether it ran on the only date it had.
pub fn is_spent(routine: &Routine) -> bool {
    matches!(routine.schedule, Schedule::Once { .. })
        && routine.last_scheduled_at.is_some()
        && routine.next_at.is_none()
}

pub fn key(id: RoutineId) -> String {
    format!("routine:{id}")
}

pub fn of_key(key: &str) -> Option<RoutineId> {
    key.strip_prefix("routine:")?.parse().ok()
}

fn owner(tx: &Tx, asked: &SaveParams, before: Option<&Routine>) -> Result<Mochi> {
    let named = asked.value.get("agentId").map(|id| serde_json::from_value::<MochiId>(id.clone())).transpose()?;
    if let Some(thread_id) = asked.thread_id {
        let own = called(tx, Who { thread_id: Some(thread_id), agent_id: None })?;
        if named.or(before.map(|routine| routine.agent_id)).is_some_and(|id| id != own.profile.id) {
            refuse!("routine: an agent schedules its own routines from its own thread");
        }
        return Ok(own);
    }
    match (before, named) {
        (Some(routine), named) if named.is_some_and(|id| id != routine.agent_id) => {
            refuse!("agentId: a routine cannot change owner")
        }
        (Some(routine), _) => tx.get(routine.agent_id),
        (None, Some(id)) => tx.get(id),
        (None, None) => Err(Error::Invalid("agentId: expected the mochi of the routine".into())),
    }
}

pub fn save(tx: &mut Tx, asked: SaveParams) -> Result<Routine> {
    let before = asked.id.map(|id| tx.get::<Routine>(id)).transpose()?;
    let mochi = owner(tx, &asked, before.as_ref())?;
    if let (Some(routine), Some(seen)) = (&before, asked.expected_revision)
        && routine.revision != seen
    {
        refuse!("routine {}: expected revision {}, received {seen}", routine.id, routine.revision);
    }
    // Whoever names the conversation of a mochi speaks for it.
    let of_agent = asked.thread_id.is_some() || matches!(tx.caller, Caller::Agent(_));
    write(tx, &mochi, before, asked.value, of_agent)
}

fn write(
    tx: &mut Tx,
    mochi: &Mochi,
    before: Option<Routine>,
    value: Map<String, Value>,
    of_agent: bool,
) -> Result<Routine> {
    let new = json!({ "id": RoutineId::new(), "revision": 0, "createdAt": tx.now, "enabled": true });
    let mut fields = before.as_ref().map_or(Ok(new), serde_json::to_value)?;
    let state = [
        "id",
        "revision",
        "createdAt",
        "builtin",
        "nextAt",
        "lastTurnId",
        "lastScheduledAt",
        "lastOutcome",
        "checkSeen",
        "quietRun",
    ];
    if of_agent && before.is_none() && value.get("builtin").is_some_and(|builtin| !builtin.is_null()) {
        refuse!(
            "builtin: only the owner adds the morning brief; ask for it with boite settings mochi request morningBrief <HH:mm> --why <reason>"
        );
    }
    for (name, value) in value {
        // An agent sends back what it was shown; how the routine went is not for it to say.
        if !state.contains(&name.as_str()) || (name == "builtin" && before.is_none()) {
            fields[name] = value;
        }
    }
    fields["agentId"] = json!(mochi.profile.id);
    fields["updatedAt"] = json!(tx.now);
    let wrong = |error| Error::Invalid(format!("routine: {error}"));
    let mut routine = serde_json::from_value::<Routine>(fields).map_err(wrong)?;
    routine.name = text("name", &routine.name, 80, true)?;
    routine.prompt = text("prompt", &routine.prompt, 4_000, true)?;
    let check = text("check", routine.check.as_deref().unwrap_or_default(), 2_000, false)?;
    routine.check = Some(check).filter(|check| !check.is_empty());
    routine.apart = routine.apart.filter(|apart| *apart);
    routine.schedule = schedule::checked(routine.schedule)?;
    if of_agent {
        refuse_agent(tx, mochi, before.as_ref(), &routine)?;
    }
    rearm(before.as_ref(), &mut routine, tx.now);
    refuse_more(tx, mochi, before.as_ref(), &routine)?;
    routine.revision += 1;
    tx.put(&routine)?;
    arm(tx, &routine)?;
    if !routine.enabled {
        facts::untell(tx, routine.agent_id, &key(routine.id))?;
    }
    if routine.builtin.is_some() {
        settings::changed(tx, routine.agent_id)?;
    }
    Ok(routine)
}

/// Whether a command runs without a question.
fn has_full_access(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::BypassPermissions | PermissionMode::Yolo)
}

/// What only its person changes in the routine of a mochi.
fn refuse_agent(tx: &Tx, mochi: &Mochi, before: Option<&Routine>, routine: &Routine) -> Result<()> {
    let name = mochi.name();
    let is_new = routine.check.is_some() && routine.check != before.and_then(|before| before.check.clone());
    if is_new && !has_full_access(tx.get::<Thread>(mochi.thread())?.permission_mode) {
        refuse!(
            "check: {name} runs in a mode that asks before a command, so it cannot give a routine one that runs by itself; the owner adds it in the routine's editor, or gives {name} full access"
        );
    }
    if before.is_some_and(|before| before.builtin.is_some() && before.enabled != routine.enabled) {
        let (on, to) = if routine.enabled { ("on", "<HH:mm>") } else { ("off", "off") };
        refuse!(
            "routine: the user turns the morning brief {on}; ask with boite settings mochi request morningBrief {to} --why <reason>"
        );
    }
    Ok(())
}

/// One that ran for its only date counts no more, until it has another date.
fn refuse_more(tx: &Tx, mochi: &Mochi, before: Option<&Routine>, routine: &Routine) -> Result<()> {
    if before.is_some_and(|before| !is_spent(before) || is_spent(routine)) {
        return Ok(());
    }
    let all = of(tx, mochi.profile.id)?;
    if before.is_none() && routine.builtin.is_some() && all.iter().any(|other| other.builtin == routine.builtin) {
        refuse!("routine: {} already has a morning brief", mochi.name());
    }
    let held = all.iter().filter(|routine| !is_spent(routine)).count();
    if held >= MOST {
        refuse!(
            "routine: {} already has {held} routines, the most an agent may hold is {MOST}; remove one before adding another",
            mochi.name()
        );
    }
    Ok(())
}

/// Another schedule counts from now. Whatever else changed, the routine comes when it was to come.
fn rearm(before: Option<&Routine>, routine: &mut Routine, now: Time) {
    let same = before.filter(|before| before.schedule == routine.schedule);
    let is_once = matches!(routine.schedule, Schedule::Once { .. });
    if same.is_none() && is_once {
        routine.last_scheduled_at = None;
    }
    let is_over = is_once && routine.last_scheduled_at.is_some();
    routine.next_at = match (&routine.schedule, same) {
        _ if !routine.enabled || is_over => None,
        (_, Some(before)) if before.enabled => before.next_at,
        (Schedule::Once { at }, _) => Some(*at),
        (schedule, _) => schedule::next(schedule, now),
    };
    if before.is_none_or(|before| before.check != routine.check) {
        (routine.check_seen, routine.quiet_run) = (None, None);
    }
}

pub fn arm(tx: &mut Tx, routine: &Routine) -> Result<()> {
    match routine.next_at {
        Some(at) => timers::set(tx, &Timer::Routine(routine.id), at),
        None if is_spent(routine) => timers::set(tx, &Timer::Routine(routine.id), tx.now + SPENT),
        None => timers::unset(tx, &Timer::Routine(routine.id)),
    }
}

/// The brief of a new mochi, which its person may change, whoever made the mochi.
pub fn morning(tx: &mut Tx, mochi: MochiId, time: Option<&str>) -> Result<()> {
    let schedule = json!({ "kind": "daily", "time": time.unwrap_or(MORNING_TIME), "timezone": schedule::zone() });
    let value = json!({
        "agentId": mochi, "name": "Morning brief", "prompt": MORNING, "schedule": schedule, "builtin": "morning", "apart": true,
    });
    let Value::Object(value) = value else { return Ok(()) };
    let mochi = tx.get(mochi)?;
    write(tx, &mochi, None, value, false).map(drop)
}

pub fn brief(db: &Db, mochi: MochiId) -> Result<Option<Routine>> {
    Ok(of(db, mochi)?.into_iter().find(|routine| routine.builtin == Some(Builtin::Morning)))
}

/// When the morning brief of a mochi comes, if it does.
pub fn brief_at(db: &Db, mochi: MochiId) -> Result<Option<String>> {
    Ok(match brief(db, mochi)? {
        Some(Routine { enabled: true, schedule: Schedule::Daily { time, .. }, .. }) => Some(time),
        _ => None,
    })
}

/// The brief comes at another time, or no more.
pub fn move_brief(tx: &mut Tx, mochi: MochiId, time: Option<&str>) -> Result<()> {
    let Some(routine) = brief(tx, mochi)? else {
        return time.map_or(Ok(()), |time| morning(tx, mochi, Some(time)));
    };
    let mut value = json!({ "enabled": time.is_some() });
    if let Some(time) = time {
        value["schedule"] = match routine.schedule {
            Schedule::Daily { timezone, days, .. } => json!(Schedule::Daily { time: time.into(), timezone, days }),
            _ => json!({ "kind": "daily", "time": time, "timezone": schedule::zone() }),
        };
    }
    let Value::Object(value) = value else { return Ok(()) };
    save(tx, SaveParams { id: Some(routine.id), expected_revision: None, thread_id: None, value }).map(drop)
}

pub fn remove(tx: &mut Tx, asked: RoutineParams) -> Result<Removed> {
    let routine = tx.get::<Routine>(asked.routine_id)?;
    if let Some(thread_id) = asked.thread_id {
        if called(tx, Who { thread_id: Some(thread_id), agent_id: None })?.profile.id != routine.agent_id {
            refuse!("routine: an agent removes only its own routines");
        }
        if routine.builtin.is_some() {
            refuse!(
                "routine: the morning brief is the user's; ask to turn it off with boite settings mochi request morningBrief off --why <reason>"
            );
        }
    }
    forget(tx, &routine)?;
    Ok(Removed { removed: true })
}

pub fn forget(tx: &mut Tx, routine: &Routine) -> Result<()> {
    timers::unset(tx, &Timer::Routine(routine.id))?;
    apart::forget(tx, routine.id)?;
    due::forget_read(tx, routine.id)?;
    tx.execute("DELETE FROM facts WHERE mochi = ?1 AND key = ?2", (routine.agent_id, key(routine.id)))?;
    tx.remove::<Routine>(routine.id)?;
    tx.mochis_changed();
    if routine.builtin.is_some() { settings::changed(tx, routine.agent_id) } else { Ok(()) }
}
