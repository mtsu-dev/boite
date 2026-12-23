//! What Douane says of the plans of its accounts, read field by field: a row that makes no sense is left out, and a text
//! is cut and holds one line.

use api::{
    Time,
    accounts::Window,
    gateway::{Display, EntryStatus, Pool, PoolCredit, PoolEntry},
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

/// What a gateway can have of each before the rest is left out. The entries are those of all its pools.
const POOLS: usize = 32;
const ENTRIES: usize = 1024;
const LINES: usize = 16;
const MOST_ACCOUNTS: u64 = 100_000;
/// What an older one gives as the error of an account that is used up.
const USED_UP: [&str; 2] = ["upstream quota exceeded", "websocket upstream quota exceeded"];

/// Reads a moment as it is written on the wire.
pub type When<'a> = &'a dyn Fn(&str) -> Option<Time>;

fn word(value: &Value, most: usize) -> Option<String> {
    let text: String = value.as_str()?.chars().map(|c| if c.is_ascii_control() { ' ' } else { c }).collect();
    let text: String = text.trim().chars().take(most).collect();
    (!text.is_empty()).then_some(text)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The first of each id, and no more than `most`.
fn each<T>(rows: &[Value], most: usize, read: impl Fn(&Value) -> Option<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut seen = HashSet::new();
    let rows = rows.iter().filter_map(read);
    rows.filter(|row| seen.insert(id(row).to_string())).take(most).collect()
}

fn is_provider(id: &str) -> bool {
    id.len() <= 32
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn pools(said: &Value, when: When) -> Vec<Pool> {
    let (mut found, mut left) = (Vec::<Pool>::new(), ENTRIES);
    for row in list(&said["providers"]).iter().take(2 * POOLS) {
        let Some(id) = row["provider"].as_str().filter(|id| is_provider(id)) else { continue };
        if found.len() == POOLS || found.iter().any(|pool| *pool.provider_id == *id) {
            continue;
        }
        let display = if row["display"] == "average" { Display::Average } else { Display::Accounts };
        let entries = each(list(&row["entries"]), left, |row| entry(row, display, when), |entry| &entry.id);
        left -= entries.len();
        let name = word(&row["name"], 80).unwrap_or_else(|| id.into());
        found.push(Pool { provider_id: id.into(), name, display, entries });
    }
    found
}

fn entry(row: &Value, display: Display, when: When) -> Option<PoolEntry> {
    let (id, label) = (word(&row["id"], 160)?, word(&row["label"], 200)?);
    let lines = |name: &str| list(&row[name]).get(..4 * LINES).unwrap_or(list(&row[name]));
    let status = EntryStatus::deserialize(&row["status"]).unwrap_or_default();
    let windows = each(lines("windows"), LINES, |row| window(row, when), |window| &window.id);
    let credits = each(lines("credits"), LINES, |row| credit(row, when), |credit| &credit.id);
    let said = word(&row["error"], 300);
    // One that names what went wrong with its reading says by that what its error is about.
    let (mut error, mut status_reason) = match row.get("read_error") {
        Some(error) => (word(error, 300), None),
        None if status == EntryStatus::Cooldown && said.as_deref().is_some_and(|said| USED_UP.contains(&said)) => {
            (None, said)
        }
        None => (said.clone(), said.filter(|_| status == EntryStatus::Error)),
    };
    if let Some(reason) = row.get("status_reason") {
        status_reason = word(reason, 300);
    }
    // The average of accounts is worth something as long as one of them answered.
    if display == Display::Average && !(windows.is_empty() && credits.is_empty()) {
        error = None;
    }
    Some(PoolEntry {
        id,
        label,
        plan: word(&row["plan"], 120),
        accounts: row["accounts"].as_u64().map_or(1, |count| count.clamp(1, MOST_ACCOUNTS) as u32),
        status,
        error,
        status_reason,
        retry_at: word(&row["retry_at"], 64).filter(|at| when(at).is_some()),
        updated_at: row["updated_at"].as_str().and_then(when),
        windows,
        credits,
    })
}

fn window(row: &Value, when: When) -> Option<Window> {
    let percent = |name: &str| row[name].as_f64().map(|share| share.clamp(0.0, 100.0));
    let id = word(&row["id"], 80)?;
    Some(Window {
        label: word(&row["label"], 80).unwrap_or_else(|| id.clone()),
        id,
        used_percent: percent("used_percent").or_else(|| Some(100.0 - percent("remaining_percent")?))?,
        resets_at: row["reset_at"].as_str().and_then(when),
        primary: (row["primary"] == true).then_some(true),
        outside_percent: row["outside_percent"].as_f64().filter(|share| (0.0..=100.0).contains(share)),
    })
}

fn credit(row: &Value, when: When) -> Option<PoolCredit> {
    let id = word(&row["id"], 80)?;
    Some(PoolCredit {
        label: word(&row["label"], 80).unwrap_or_else(|| id.clone()),
        id,
        unit: word(&row["unit"], 24),
        remaining: row["remaining"].as_f64(),
        limit: row["limit"].as_f64(),
        used: row["used"].as_f64(),
        resets_at: row["reset_at"].as_str().and_then(when),
    })
}

/// What it knew of an account before it failed is old, not gone.
pub fn with_what_was_known(mut pools: Vec<Pool>, before: &[Pool]) -> Vec<Pool> {
    for pool in &mut pools {
        let Some(before) = before.iter().find(|one| one.provider_id == pool.provider_id) else { continue };
        for entry in &mut pool.entries {
            let failed = entry.error.is_some() || entry.status == EntryStatus::Error;
            let Some(known) = before.entries.iter().find(|one| failed && one.id == entry.id) else { continue };
            let is_new = !(entry.windows.is_empty() && entry.credits.is_empty());
            entry.updated_at = entry.updated_at.filter(|_| is_new).or(known.updated_at);
            if entry.windows.is_empty() {
                entry.windows.clone_from(&known.windows);
            }
            if entry.credits.is_empty() {
                entry.credits.clone_from(&known.credits);
            }
        }
    }
    pools
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(said: &Value) -> Vec<Pool> {
        pools(said, &|text| (text == "today").then(Time::now))
    }

    #[test]
    fn a_row_that_makes_no_sense_is_left_out() {
        let pools = read(&json!({ "providers": [
            { "provider": "bad provider id", "entries": [{ "id": "a", "label": "A" }] },
            { "provider": "codex", "display": "sideways", "entries": [
                { "id": "no-label" },
                { "id": "x", "label": format!("Codex\u{0} {}", "n".repeat(400)), "accounts": -3, "status": "exploded",
                  "error": "e".repeat(900), "credits": [{ "id": "c", "remaining": "12" }], "windows": [
                    { "id": "primary", "label": "Weekly", "used_percent": 180, "reset_at": "never", "primary": "yes" },
                    { "id": "missing" }, { "id": "left", "remaining_percent": 25, "primary": true, "outside_percent": 101 },
                    { "id": "left", "remaining_percent": 50 }] },
                { "id": "x", "label": "duplicate" }] },
            { "provider": "codex", "entries": [] }] }));
        let [codex] = &*pools else { panic!("{pools:?}") };
        let [entry] = &*codex.entries else { panic!("{codex:?}") };
        assert_eq!((entry.label.len(), entry.label.contains('\0'), entry.accounts), (200, false, 1));
        assert_eq!((entry.error.as_ref().map(String::len), entry.status), (Some(300), EntryStatus::Ready));
        let windows: Vec<_> = entry.windows.iter().map(|one| (&*one.label, one.used_percent, one.primary)).collect();
        assert_eq!(windows, [("Weekly", 100.0, None), ("left", 75.0, Some(true))]);
        assert!(entry.windows.iter().all(|one| one.resets_at.is_none() && one.outside_percent.is_none()));
        assert_eq!((&*entry.credits[0].label, entry.credits[0].remaining), ("c", None));
    }

    #[test]
    fn the_first_ones_stay_when_there_are_too_many() {
        let rows = |count: usize, of: &str| {
            (0..count)
                .map(|n| {
                    json!({ "id": format!("{of}-{n}"), "label": "L",
            "used_percent": n })
                })
                .collect::<Vec<_>>()
        };
        let mut entries = rows(1050, "entry");
        entries[0]["windows"] = json!(rows(64, "window"));
        let more = (0..40).map(|n| json!({ "provider": format!("more-{n}"), "entries": rows(1, "later") }));
        let all: Vec<_> = [json!({ "provider": "first", "entries": entries })].into_iter().chain(more).collect();
        let pools = read(&json!({ "providers": all }));
        assert_eq!((pools.len(), pools[0].entries.len(), pools[0].entries[0].windows.len()), (POOLS, ENTRIES, LINES));
        assert!(pools[1..].iter().all(|pool| pool.entries.is_empty()));
    }

    #[test]
    fn an_account_that_waits_is_not_one_that_cannot_be_read() {
        let said = |entries: Value, display: &str| json!({ "providers": [{ "provider": "claude", "display": display, "entries": entries }] });
        let (window, full) = (json!([{ "id": "week", "used_percent": 40 }]), "upstream quota exceeded");
        let one = |more: Value| {
            let mut row = json!({ "id": "a", "label": "A", "status": "cooldown", "error": full });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            row
        };
        let of = |row: Value, display: &str| read(&said(json!([row]), display)).remove(0).entries.remove(0);
        let old = of(one(json!({ "windows": window, "updated_at": "today", "retry_at": "whenever" })), "accounts");
        assert_eq!((&old.error, old.status_reason.as_deref(), &old.retry_at), (&None, Some(full), &None));
        let failed = of(one(json!({ "read_error": full })), "accounts");
        assert_eq!((failed.error.as_deref(), &failed.status_reason), (Some(full), &None));
        let auth = of(one(json!({ "status": "error", "error": "expired" })), "accounts");
        assert_eq!((auth.error.as_deref(), auth.status_reason.as_deref()), (Some("expired"), Some("expired")));
        let average = of(one(json!({ "read_error": "one timed out", "windows": window })), "average");
        assert_eq!(average.error, None);

        // What it said last stays, with when that was.
        let pool = |entry: PoolEntry| {
            vec![Pool {
                provider_id: "claude".into(),
                name: "Claude".into(),
                display: Display::Accounts,
                entries: vec![entry],
            }]
        };
        let now = with_what_was_known(pool(failed), &pool(old.clone())).remove(0).entries.remove(0);
        assert_eq!((&now.windows, now.updated_at), (&old.windows, old.updated_at));
        assert!(now.error.is_some() && old.updated_at.is_some());
    }
}
