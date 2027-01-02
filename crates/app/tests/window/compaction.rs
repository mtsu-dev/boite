//! When conversations are made shorter by themselves, for all of them and for those of one kind.

use super::{Core, Window};
use api::settings::{AutoCompact, Moment};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

const FLOOR: &str = "Smallest context compacted before the cache expires";

/// Presses one of the small choices of a line, which has its name before its own.
fn choose(window: &mut Window, of: &str, name: &str) {
    window.reach(&format!("{of}: {name}"));
    window.wait();
}

fn rule(core: &Core) -> AutoCompact {
    core.settings().auto_compact.expect("a rule")
}

#[test]
fn a_person_says_when_all_conversations_are_compacted() {
    let Some(core) = Core::start("compaction") else { return };
    let mut window = core.window();
    window.page("System");
    // The core begins with the moment that is recommended, and no limit.
    window.flip("Token limit");
    window.wait();
    assert_eq!(rule(&core).tokens.map(|tokens| tokens.0), Some(200_000));
    choose(&mut window, "Token limit", "400K");
    assert_eq!(rule(&core).tokens.map(|tokens| tokens.0), Some(400_000));
    window.fill("Token limit", "12");
    window.see("A whole number from 1000 to 10000000.");
    window.fill("Token limit", "123000");
    window.wait();
    assert_eq!(rule(&core).tokens.map(|tokens| tokens.0), Some(123_000));
    choose(&mut window, FLOOR, "Any size");
    assert_eq!(rule(&core).cache_expiry_min_tokens, Some(None));
    choose(&mut window, "Shortest cache compacted before it expires", "30\u{a0}min");
    assert_eq!(rule(&core).cache_expiry_min_cache_seconds.flatten().map(|least| least.0), Some(1800));
    window.flip("As soon as the agent has finished");
    window.wait();
    assert_eq!(rule(&core).moments.0, [Moment::TurnEnd, Moment::CacheExpiry]);
    // With no moment and no limit there is nothing left of the rule.
    window.flip("As soon as the agent has finished");
    window.flip("Before the prompt cache expires");
    window.gone(&format!("{FLOOR}: Any size"));
    // Its switch goes with the rule.
    window.take(Role::Switch, "Token limit");
    window.wait();
    assert_eq!(core.settings().auto_compact, None);
    // Back on, it is the rule that the core begins with.
    window.flip("Automatic compaction");
    window.wait();
    assert_eq!(rule(&core), AutoCompact::default());
}

#[test]
fn the_mochis_are_compacted_in_their_own_way() {
    let Some(core) = Core::start("compaction-kinds") else { return };
    let mut window = core.window();
    window.page("System");
    window.reach("Mochis");
    window.see("Uses the common settings.");
    window.flip("Customize Mochis");
    window.wait();
    let bot = |core: &Core| core.settings().compaction_by_type.bot;
    assert_eq!(bot(&core).expect("a rule").auto_compact, core.settings().auto_compact);
    window.flip("Token limit");
    window.flip("Background compaction");
    window.fill("Claude summary instructions", "Keep the names.");
    window.wait();
    let own = bot(&core).expect("a rule");
    assert_eq!(own.auto_compact.and_then(|rule| rule.tokens).map(|tokens| tokens.0), Some(200_000));
    assert!(own.background_compaction);
    assert_eq!(own.compaction_summary.as_deref(), Some("Keep the names."));
    // The others keep theirs, and the common rule is as it was.
    let all = core.settings();
    assert!(all.compaction_by_type.agent.is_none() && !all.background_compaction && all.compaction_summary.is_none());
    assert_eq!(all.auto_compact.and_then(|rule| rule.tokens), None);
    window.reach("Subagents");
    let field = |window: &egui_kittest::Harness<app::App>| {
        window.query_by_role_and_label(Role::TextInput, "Token limit").is_some()
    };
    window.until("the common rule", |window| !field(window));
    window.reach("Mochis");
    window.until("its own rule", field);
    window.flip("Customize Mochis");
    window.wait();
    assert_eq!(bot(&core), None);
}

#[cfg(unix)]
#[test]
fn what_is_changed_before_the_core_answers_is_kept() {
    let Some(core) = Core::start("compaction-slow") else { return };
    let mut window = core.window();
    window.page("System");
    window.until("the rule", |window| window.query_by_role_and_label(Role::Switch, "Token limit").is_some());
    core.stalled(|| {
        window.flip("Token limit");
        window.flip("Background compaction");
        // The limit is still on, as the person left it.
        choose(&mut window, "Token limit", "400K");
    });
    window.until("both", |_| core.settings().background_compaction);
    window.until("the limit", |_| rule(&core).tokens.is_some_and(|tokens| tokens.0 == 400_000));
}
