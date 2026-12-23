//! Reads settings, and says which one is wrong. Each has [its own rule](api::rules); what is here is about several
//! at once.

use crate::error::misread;
use api::settings::{AutoCompact, ProxyKind, ProxyMode, Settings, UserAgentMode, WorktreeStorage};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

/// The characters of one block of the guide, and of all of them.
const BLOCK: usize = 4_000;
const BLOCKS: usize = 40_000;

/// The blocks of the guide that a person may write their own way.
const EDITABLE: [(&str, &str); 5] = [
    ("every", "shortAnswers"),
    (
        "agent",
        "intro where pr done panel web windows desktop visuals view decisions ask secrets state tasks projects skills",
    ),
    ("mochi", "intro who talk alone memory wakes threads tools settings"),
    ("delegation", "head off brief results workflow council reminderWorkflow reminderDelegate"),
    ("coordination", "guide contactsList contactsAsk contactsSelf contactsLimits"),
];

/// The blocks of what Boite no longer does.
const RETIRED: [&str; 1] = ["agent.goals"];

pub struct Wrong {
    /// The path of the value, from the name of its setting.
    pub field: String,
    pub message: String,
}

fn wrong<T>(field: impl Into<String>, expected: &str) -> Result<T, Wrong> {
    let field = field.into();
    Err(Wrong { message: format!("{field} must be {expected}"), field })
}

pub fn read(chosen: &Map<String, Value>) -> Result<Settings, Wrong> {
    let mut settings: Settings = serde_path_to_error::deserialize(chosen).map_err(|error| {
        let field = error.path().to_string();
        if field.starts_with("titleModel") {
            let message = "titleModel must be null, or a provider and one of its models".into();
            return Wrong { message, field };
        }
        Wrong { message: misread(&field, &error.inner().to_string()), field }
    })?;
    if let Some(rule) = &mut settings.auto_compact {
        compacts("autoCompact", rule)?;
    }
    let types = &mut settings.compaction_by_type;
    for (name, policy) in [("agent", &mut types.agent), ("subagent", &mut types.subagent), ("bot", &mut types.bot)] {
        if let Some(rule) = policy.as_mut().and_then(|policy| policy.auto_compact.as_mut()) {
            compacts(&format!("compactionByType.{name}.autoCompact"), rule)?;
        }
    }
    if matches!(settings.memory_reserve_mb.0, 1..256) {
        return wrong("memoryReserveMb", "zero, or between 256 and 1048576");
    }
    if let Some(proxy) = &settings.subscription_proxy
        && proxy.mode == Some(ProxyMode::Local)
        && proxy.kind != ProxyKind::Douane
    {
        return wrong("subscriptionProxy.kind", "douane when its mode is local");
    }
    profiles(&mut settings, chosen.contains_key("browserProfiles"))?;
    settings.boite_instructions = instructions(settings.boite_instructions)?;
    Ok(settings)
}

/// The folder that a setting names, for the machine that will write in it.
pub fn folder(settings: &Settings) -> Option<&str> {
    match &settings.worktree_storage {
        WorktreeStorage::Project { directory } => directory.as_ref().map(|folder| &*folder.0),
        WorktreeStorage::Shared { directory } => Some(&directory.0),
    }
}

fn compacts(field: &str, rule: &mut AutoCompact) -> Result<(), Wrong> {
    rule.moments.0.sort_unstable();
    if rule.moments.0.is_empty() && rule.tokens.is_none() {
        return wrong(format!("{field}.moments"), "a list of at least one moment when there is no limit of tokens");
    }
    Ok(())
}

fn profiles(settings: &mut Settings, all: bool) -> Result<(), Wrong> {
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    for profile in &mut settings.browser_profiles.0 {
        if profile.id.0 == "default"
            || !ids.insert(profile.id.0.clone())
            || !names.insert(profile.name.0.to_lowercase())
        {
            return wrong("browserProfiles", "a list where no id and no name comes twice, and none is default");
        }
        profile.user_agent = profile.user_agent.take().filter(|agent| !agent.value.0.is_empty());
        if let Some(agent) = &profile.user_agent
            && agent.mode == UserAgentMode::Suffix
            && agent.value.0.to_lowercase().starts_with("mozilla/")
        {
            // The browser would send its own before it.
            return wrong(
                "browserProfiles.userAgent.mode",
                "replace for a whole User-Agent, which starts with Mozilla/",
            );
        }
    }
    let default = &settings.browser_default_profile.0;
    if all && default != "default" && !ids.contains(default) {
        return wrong("browserDefaultProfile", "default, or the id of one of the profiles");
    }
    Ok(())
}

/// Whether a person may write this block of the guide in their own words.
pub fn is_editable(id: &str) -> bool {
    let known = |(part, block): (&str, &str)| {
        EDITABLE.iter().any(|(known, blocks)| *known == part && blocks.split(' ').any(|one| one == block))
    };
    id.split_once('.').is_some_and(known)
}

fn instructions(blocks: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, Wrong> {
    let mut kept = BTreeMap::new();
    for (id, text) in blocks {
        if RETIRED.contains(&&*id) {
            continue;
        }
        if !is_editable(&id) {
            return wrong(format!("boiteInstructions.{id}"), "a block of the guide that can be edited");
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.chars().count() > BLOCK {
            return wrong(format!("boiteInstructions.{id}"), "at most 4000 characters");
        }
        kept.insert(id, text);
    }
    if kept.values().map(|text| text.chars().count()).sum::<usize>() > BLOCKS {
        return wrong("boiteInstructions", "at most 40000 characters in all");
    }
    Ok(kept)
}
