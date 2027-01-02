//! Whether a conversation can go on, as far as the plan that pays for it is known.

use super::{Haste, Reading, read};
use crate::{
    App,
    error::Result,
    gateway::{self, dsh::sources, quotas},
    providers::Provider,
    store::{Db, Document},
    turns,
};
use api::{
    Time,
    accounts::{Account, Limits, Window},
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

/// Asks what pays for a conversation.
pub async fn ask(app: &'static App, thread: &Thread, haste: Haste) -> Result<Room> {
    if app.read(|view| is_pooled(view, app, thread))? {
        quotas::read(app, haste).await?;
    } else {
        let account = app.read(|view| view.get::<Account>(thread.account_id))?;
        read(app, &account, haste).await?;
    }
    app.read(|view| known(view, app, thread))
}

/// The accounts of a gateway pay for it, rather than its own.
pub fn is_pooled(db: &Db, app: &App, thread: &Thread) -> Result<bool> {
    let served = gateway::of(db, &*app.providers.get(&thread.provider_id)?)?;
    let is_douane = thread.model.as_deref().is_some_and(|model| model.starts_with("douane/"));
    Ok(served.is_some_and(|gateway| gateway.pays() || is_douane))
}

/// The model that would answer. Where nobody chose one, Codex takes the one of its own settings, and said which it was.
/// DeepSeek Harness takes the first of its list.
fn model(db: &Db, thread: &Thread, provider: &Provider) -> Result<String> {
    let chosen = thread.model.clone().unwrap_or_default();
    if !matches!(&*chosen, "" | "default") {
        return Ok(chosen);
    }
    match &*provider.speaks {
        "codex-appserver" => {}
        "dsh" => return gateway::dsh::first(db, provider, thread.account_id),
        _ => return Ok(chosen),
    }
    let ran = turns::last(db, thread.id)?.map(|turn| turn.execution);
    let ran = ran.filter(|ran| ran.provider_id == thread.provider_id && ran.model == thread.model);
    Ok(ran.and_then(|ran| ran.effective_model).unwrap_or(chosen))
}

pub fn known(db: &Db, app: &App, thread: &Thread) -> Result<Room> {
    let provider = app.providers.get(&thread.provider_id)?;
    let model = &*model(db, thread, &provider)?;
    // Only Douane knows whose accounts one of its own models takes, so it is asked, and says when it has none.
    if provider.speaks == "dsh" && sources::is_auto(model) {
        return Ok(Room::Open);
    }
    if is_pooled(db, app, thread)? {
        let pools = quotas::kept(db)?.providers;
        let Some(pool) = pool_of(&pools, &provider.id, &provider.speaks, model) else { return Ok(Room::Unknown) };
        return Ok(pool_room(pool, model, Time::now()).0);
    }
    let reading = Reading::of(db, thread.account_id)?;
    if reading.is_lost() {
        return Ok(Room::Unknown);
    }
    Ok(windows_room(counted(&reading.limits, &provider, model), Time::now()))
}

/// The windows of the account of a conversation that are used up. Those of a gateway have no name here: one of its
/// accounts that has room is enough.
pub fn spent(db: &Db, app: &App, thread: &Thread) -> Result<Vec<String>> {
    live(db, app, thread, |window| window.used_percent >= 100.0)
}

/// Whether the last reading still tells of each of these windows.
pub fn tells_of(db: &Db, app: &App, thread: &Thread, windows: &[String]) -> Result<bool> {
    let told = live(db, app, thread, |_| true)?;
    Ok(windows.iter().all(|window| told.contains(window)))
}

fn live(db: &Db, app: &App, thread: &Thread, is_one: impl Fn(&Window) -> bool) -> Result<Vec<String>> {
    if is_pooled(db, app, thread)? {
        return Ok(vec![]);
    }
    let (provider, now) = (app.providers.get(&thread.provider_id)?, Time::now());
    let (model, reading) = (model(db, thread, &provider)?, Reading::of(db, thread.account_id)?);
    let live = counted(&reading.limits, &provider, &model)
        .filter(|window| is_one(window) && window.resets_at.is_none_or(|at| at > now));
    Ok(live.map(|window| window.id.clone()).collect())
}

/// The windows that hold back whoever works with a model.
fn counted<'a>(limits: &'a Limits, provider: &Provider, model: &'a str) -> impl Iterator<Item = &'a Window> {
    let windows = its_own(limits, &provider.id, &provider.speaks, model);
    windows.iter().filter(move |window| applies(&window.id, model))
}

/// The windows that an agent says of its own account, if that pays for the model.
fn its_own<'a>(limits: &'a Limits, provider: &str, speaks: &str, model: &str) -> &'a [Window] {
    // OpenCode says how far a Go subscription is, which pays for the models of Go and no others.
    if matches!(provider, "opencode" | "opencode-v2") && !model.starts_with("opencode-go/") {
        return &[];
    }
    // The models of Muse are called Spark too, and only Codex counts its own apart.
    if speaks == "codex-appserver" && is_spark(model) {
        return limits.scoped_windows.as_ref().and_then(|scoped| scoped.get("spark")).map_or(&[], Vec::as_slice);
    }
    &limits.windows
}

/// When the first of the used up accounts of a gateway starts again, even if nobody knows how the others are.
pub fn first_back(db: &Db, app: &App, thread: &Thread) -> Result<Option<Time>> {
    if !is_pooled(db, app, thread)? {
        return Ok(None);
    }
    let provider = app.providers.get(&thread.provider_id)?;
    let model = &*model(db, thread, &provider)?;
    let pools = quotas::kept(db)?.providers;
    Ok(pool_of(&pools, &provider.id, &provider.speaks, model).and_then(|pool| pool_room(pool, model, Time::now()).1))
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
fn pool_of<'a>(pools: &'a [Pool], provider: &str, speaks: &str, model: &str) -> Option<&'a Pool> {
    if speaks == "dsh" {
        // It works with the accounts of the source it is on alone.
        return pools.iter().find(|pool| pool.provider_id.to_lowercase() == sources::plan(model));
    }
    let model = model.strip_prefix("douane/").unwrap_or(model);
    let agent = match speaks {
        "claude-sdk" => "claude",
        "codex-appserver" => "codex",
        _ => provider,
    };
    let named = |vendor: &str| pools.iter().find(|pool| vendor_of(&pool.provider_id) == vendor_of(vendor));
    let vendor = model.split_once('/').map(|(vendor, _)| vendor);
    vendor.and_then(named).or_else(|| named(provider)).or_else(|| named(agent))
}

/// Whether one of the accounts of a pool has room, and when the first of those that are used up starts again.
fn pool_room(pool: &Pool, model: &str, now: Time) -> (Room, Option<Time>) {
    let is_codex = vendor_of(&pool.provider_id) == "codex";
    let (mut until, mut has_room, mut all_spent) = (None::<Time>, false, true);
    for entry in pool.entries.iter().filter(|entry| entry.status != EntryStatus::Disabled) {
        let windows = entry.windows.iter().filter(|window| {
            let is_its_own = !is_codex || is_spark(&format!("{} {}", window.id, window.label)) == is_spark(model);
            is_its_own && applies(&window.id, model)
        });
        match windows_room(windows, now) {
            Room::Spent(reset) if entry.error.is_none() => until = [until, reset].into_iter().flatten().min(),
            // The mean of several accounts says nothing of the one that would answer.
            Room::Open if entry.status == EntryStatus::Ready && entry.error.is_none() && entry.accounts == 1 => {
                has_room = true;
            }
            Room::Open | Room::Spent(_) | Room::Unknown => all_spent = false,
        }
    }
    let room = match until {
        _ if has_room => Room::Open,
        Some(_) if all_spent => Room::Spent(until),
        _ => Room::Unknown,
    };
    (room, until)
}

fn vendor_of(id: &str) -> &str {
    match id {
        "grok" => "xai",
        "anthropic" => "claude",
        "openai" => "codex",
        "muse" => "meta",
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
    // It has a pool of its own, which the other models of Gemini do not draw on.
    if window.starts_with("gemini-argon-") {
        return model.to_lowercase().contains("argon");
    }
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
        Window {
            id: id.into(),
            label: id.into(),
            used_percent,
            resets_at,
            duration_ms: None,
            primary: None,
            outside_percent: None,
        }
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
    fn an_account_pays_for_the_models_its_plan_has() {
        let apart = [("spark".to_string(), vec![window("w", 100.0, 300)])].into();
        let limits = Limits { windows: vec![window("w", 4.0, 300)], scoped_windows: Some(apart), ..Limits::default() };
        let room = |provider: &str, speaks: &str, model: &str| {
            windows_room(its_own(&limits, provider, speaks, model).iter(), NOW)
        };
        assert_eq!(room("codex", "codex-appserver", "gpt-6-codex-spark"), Room::Spent(Some(Time(300))));
        for (provider, speaks, model) in [
            ("codex", "codex-appserver", "gpt-6"),
            ("muse", "muse", "muse-spark-1.3"),
            ("opencode-v2", "acp", "opencode-go/deepseek-v4"),
        ] {
            assert_eq!(room(provider, speaks, model), Room::Open, "{model}");
        }
        assert_eq!(room("opencode", "acp", "openrouter/deepseek-v4"), Room::Unknown, "Go does not pay for it");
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
            ("gemini-argon-wtu-weekly", "gemini-4-neon-high", false),
            ("gemini-argon-wtu-weekly", "Gemini-4-Argon", true),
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
            logo: None,
            display: Display::Accounts,
            entries,
        };
        let spent = |reset| vec![window("w", 100.0, reset)];
        let codex = of("codex", vec![entry("a", 1, spent(300)), entry("b", 1, spent(200))]);
        let claude = of("claude", vec![entry("a", 1, spent(300)), entry("b", 1, vec![window("w", 4.0, 300)])]);
        let mean = of("xai", vec![entry("a", 3, vec![window("w", 4.0, 300)])]);
        let spark = of("codex", vec![entry("a", 1, vec![window("w", 100.0, 300), window("spark-w", 1.0, 300)])]);
        let read = |pools: &[Pool], provider: &str, speaks: &str, model: &str| {
            pool_of(pools, provider, speaks, model).map(|pool| pool_room(pool, model, NOW))
        };
        let is = |reset| Some((Room::Spent(Some(Time(reset))), Some(Time(reset))));
        let pools = [codex, claude, mean];
        assert_eq!(read(&pools, "codex", "codex-appserver", "gpt-6"), is(200));
        assert_eq!(read(&pools, "claude", "claude-sdk", "opus"), Some((Room::Open, Some(Time(300)))));
        assert_eq!(read(&pools, "claude", "claude-sdk", "openai/gpt-6"), is(200));
        assert_eq!(read(&pools, "opencode", "opencode", "douane/anthropic/opus").unwrap().0, Room::Open);
        assert_eq!(read(&pools, "grok", "acp", "grok-5"), Some((Room::Unknown, None)), "a mean proves nothing");
        assert_eq!(read(&pools, "pi", "pi", "model"), None);
        let pools = [spark];
        assert_eq!(read(&pools, "codex", "codex-appserver", "gpt-6-codex-spark").unwrap().0, Room::Open);
        assert_eq!(read(&pools, "codex", "codex-appserver", "gpt-6"), is(300));

        // Two agents have a plan by another name than theirs, and one account of three cannot be read.
        let unread = || PoolEntry { error: Some("late".into()), ..entry("c", 1, vec![]) };
        let meta = of("meta", vec![entry("a", 1, spent(300))]);
        let go = of("opencode_go", vec![entry("a", 1, spent(300)), entry("b", 1, spent(200)), unread()]);
        let pools = [meta, go];
        assert_eq!(read(&pools, "muse", "muse", "muse-spark-1.3"), is(300));
        let on_go = read(&pools, "dsh", "dsh", "opencode_go/deepseek-v4.1-flash");
        assert_eq!(on_go, Some((Room::Unknown, Some(Time(200)))));

        // That one has the accounts of its source, and nobody else's.
        let used = |plan: &str, percent| of(plan, vec![entry("a", 1, vec![window("w", percent, 300)])]);
        let room = |pools: &[Pool], model: &str| read(pools, "dsh", "dsh", model).map(|(room, _)| room);
        let spent = Room::Spent(Some(Time(300)));
        let pools = [used("opencode_go", 100.0), used("Nexus", 40.0), used("openrouter", 0.0)];
        assert_eq!(room(&pools, "opencode_go/deepseek-v4.1-flash"), Some(spent));
        assert_eq!(room(&pools, "nexus/deepseek-v4p1-flash"), Some(Room::Open));
        assert_eq!(room(&pools, "opendesign/deepseek-v4.1-flash"), None, "nobody said a word of it");
        assert_eq!(room(&pools, sources::AUTO), None, "only Douane knows whose accounts it takes");
    }
}
