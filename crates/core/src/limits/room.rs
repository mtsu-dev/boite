//! Whether a conversation can go on, as far as the plan that pays for it is known.

use super::{Haste, Reading, document, read};
use crate::{
    App,
    error::Result,
    gateway::{self, quotas},
    store::Db,
};
use api::{
    Time,
    accounts::{Account, Window},
    gateway::{EntryStatus, Pool},
    threads::Thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Open,
    /// Used up, until its last window starts again when that is known.
    Spent(Option<Time>),
    Unknown,
}

/// Asks what pays for a conversation, whatever is already known.
pub async fn ask(app: &'static App, thread: &Thread) -> Result<Room> {
    if app.read(|view| is_pooled(view, app, thread))? {
        quotas::read(app, Haste::Now).await?;
    } else {
        let account = app.read(|view| view.get::<Account>(thread.account_id))?;
        read(app, &account, Haste::Now).await?;
    }
    app.read(|view| known(view, app, thread))
}

/// The accounts of a gateway pay for it, rather than its own.
fn is_pooled(db: &Db, app: &App, thread: &Thread) -> Result<bool> {
    let served = gateway::of(db, &*app.providers.get(&thread.provider_id)?)?;
    Ok(served.is_some_and(|gateway| gateway.pays() || model(thread).starts_with("douane/")))
}

fn model(thread: &Thread) -> &str {
    thread.model.as_deref().unwrap_or_default()
}

pub fn known(db: &Db, app: &App, thread: &Thread) -> Result<Room> {
    let model = model(thread);
    if is_pooled(db, app, thread)? {
        let speaks = &*app.providers.get(&thread.provider_id)?.speaks;
        let pools = quotas::kept(db)?.providers;
        return Ok(pool(&pools, &thread.provider_id, speaks, model, Time::now()));
    }
    let reading: Reading = db.document(&document(thread.account_id))?;
    if reading.error.is_some() {
        return Ok(Room::Unknown);
    }
    let mut scoped = reading.limits.scoped_windows.unwrap_or_default();
    let windows = if is_spark(model) { scoped.remove("spark").unwrap_or_default() } else { reading.limits.windows };
    Ok(windows_room(windows.iter().filter(|window| applies(&window.id, model)), Time::now()))
}

fn windows_room<'a>(windows: impl Iterator<Item = &'a Window>, now: Time) -> Room {
    // Nothing is known of a window that started again since.
    let live: Vec<_> = windows.filter(|window| window.resets_at.is_none_or(|at| at > now)).collect();
    let mut spent = live.iter().filter(|window| window.used_percent >= 100.0).peekable();
    match (live.is_empty(), spent.peek()) {
        (true, _) => Room::Unknown,
        (false, None) => Room::Open,
        (false, Some(_)) => Room::Spent(spent.filter_map(|window| window.resets_at).max()),
    }
}

/// The vendor whose accounts serve a model is the one its name says, or else the one of the agent.
fn pool(pools: &[Pool], provider: &str, speaks: &str, model: &str, now: Time) -> Room {
    let model = model.strip_prefix("douane/").unwrap_or(model);
    let agent = match speaks {
        "claude-sdk" => "claude",
        "codex-appserver" => "codex",
        _ => provider,
    };
    let named = |vendor: &str| pools.iter().find(|pool| vendor_of(&pool.provider_id) == vendor_of(vendor));
    let vendor = model.split_once('/').map(|(vendor, _)| vendor);
    let Some(pool) = vendor.and_then(named).or_else(|| named(provider)).or_else(|| named(agent)) else {
        return Room::Unknown;
    };
    let is_codex = vendor_of(&pool.provider_id) == "codex";
    let mut until: Option<Time> = None;
    let mut all_spent = true;
    for entry in pool.entries.iter().filter(|entry| entry.status != EntryStatus::Disabled) {
        let windows = entry.windows.iter().filter(|window| {
            let is_its_own = !is_codex || is_spark(&format!("{} {}", window.id, window.label)) == is_spark(model);
            is_its_own && applies(&window.id, model)
        });
        match windows_room(windows, now) {
            // The mean of several accounts says nothing of the one that would answer.
            Room::Open if entry.status == EntryStatus::Ready && entry.error.is_none() && entry.accounts == 1 => {
                return Room::Open;
            }
            Room::Spent(reset) if entry.error.is_none() => until = [until, reset].into_iter().flatten().min(),
            Room::Open | Room::Spent(_) | Room::Unknown => all_spent = false,
        }
    }
    if all_spent && until.is_some() { Room::Spent(until) } else { Room::Unknown }
}

fn vendor_of(id: &str) -> &str {
    match id {
        "grok" => "xai",
        "anthropic" => "claude",
        "openai" => "codex",
        other => other,
    }
}

fn is_spark(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("spark") || name.contains("bengalfox")
}

fn family(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    ["opus", "sonnet", "haiku", "fable", "gemini", "gpt", "claude"].into_iter().find(|family| name.contains(family))
}

/// Some windows are of a few models only.
fn applies(window: &str, model: &str) -> bool {
    let model = family(model).unwrap_or("claude");
    if window.starts_with("3p-") {
        return model != "gemini";
    }
    let scope = ["model:", "five_hour_", "seven_day_"].iter().find_map(|start| window.strip_prefix(start));
    let scope = scope
        .or_else(|| Some(window).filter(|id| ["gemini-", "claude-", "gpt-"].iter().any(|start| id.starts_with(start))));
    scope
        .and_then(family)
        .is_none_or(|scope| scope == model || scope == "claude" && model != "gemini" && model != "gpt")
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::gateway::{Display, PoolEntry};

    const NOW: Time = Time(100);

    fn window(id: &str, used_percent: f64, resets_at: i64) -> Window {
        let resets_at = Some(Time(resets_at));
        Window { id: id.into(), label: id.into(), used_percent, resets_at, primary: None, outside_percent: None }
    }

    #[test]
    fn a_plan_has_room_when_no_window_is_used_up() {
        let room = |windows: &[Window]| windows_room(windows.iter(), NOW);
        assert_eq!(room(&[]), Room::Unknown);
        assert_eq!(room(&[window("a", 100.0, 90)]), Room::Unknown, "it started again since");
        assert_eq!(room(&[window("a", 100.0, 90), window("b", 99.0, 200)]), Room::Open);
        assert_eq!(
            room(&[window("a", 100.0, 150), window("b", 100.0, 200), window("c", 1.0, 900)]),
            Room::Spent(Some(Time(200)))
        );
    }

    #[test]
    fn a_window_is_of_the_models_it_names() {
        for (window, model, is) in [
            ("five_hour", "claude-opus-5-6", true),
            ("seven_day_opus", "claude-opus-5-6", true),
            ("seven_day_opus", "sonnet", false),
            ("model:Fable", "claude-fable-5-2", true),
            ("model:Fable", "", false),
            ("gemini-5h", "gemini-4-pro", true),
            ("gemini-5h", "claude-opus-5-6", false),
            ("3p-weekly", "claude-opus-5-6", true),
            ("3p-weekly", "gemini-4-pro", false),
            ("primary", "gpt-6", true),
        ] {
            assert_eq!(applies(window, model), is, "{window} {model}");
        }
    }

    #[test]
    fn a_pool_has_room_when_one_account_has() {
        let entry = |id: &str, accounts, windows| PoolEntry {
            id: id.into(),
            label: id.into(),
            plan: None,
            accounts,
            status: EntryStatus::Ready,
            error: None,
            status_reason: None,
            retry_at: None,
            updated_at: None,
            windows,
            credits: vec![],
        };
        let of = |provider: &str, entries| Pool {
            provider_id: provider.into(),
            name: provider.into(),
            display: Display::Accounts,
            entries,
        };
        let spent = |reset| vec![window("w", 100.0, reset)];
        let codex = of("codex", vec![entry("a", 1, spent(300)), entry("b", 1, spent(200))]);
        let claude = of("claude", vec![entry("a", 1, spent(300)), entry("b", 1, vec![window("w", 4.0, 300)])]);
        let mean = of("xai", vec![entry("a", 3, vec![window("w", 4.0, 300)])]);
        let spark = of("codex", vec![entry("a", 1, vec![window("w", 100.0, 300), window("spark-w", 1.0, 300)])]);
        let pools = [codex, claude, mean];
        assert_eq!(pool(&pools, "codex", "codex-appserver", "gpt-6", NOW), Room::Spent(Some(Time(200))));
        assert_eq!(pool(&pools, "claude", "claude-sdk", "opus", NOW), Room::Open);
        assert_eq!(pool(&pools, "claude", "claude-sdk", "openai/gpt-6", NOW), Room::Spent(Some(Time(200))));
        assert_eq!(pool(&pools, "opencode", "opencode", "douane/anthropic/opus", NOW), Room::Open);
        assert_eq!(pool(&pools, "grok", "acp", "grok-5", NOW), Room::Unknown, "a mean proves nothing");
        assert_eq!(pool(&pools, "pi", "pi", "model", NOW), Room::Unknown);
        let pools = [spark];
        assert_eq!(pool(&pools, "codex", "codex-appserver", "gpt-6-codex-spark", NOW), Room::Open);
        assert_eq!(pool(&pools, "codex", "codex-appserver", "gpt-6", NOW), Room::Spent(Some(Time(300))));
    }
}
