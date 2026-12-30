//! What another value of a setting changes, as its page says it: each part that is not the same, by its name.

use super::{
    compaction::{self, ANY_SIZE, INHERITS, LEAST_SECONDS, LEAST_TOKENS, NATIVE, WHEN},
    lines::CARDS,
    names,
    table::{
        Control::{Choice, Number},
        Line,
    },
    titles, transcripts, worktrees,
};
use crate::{
    store::Store,
    texts::{FOLDER_HERE, NONE, SWITCHED_OFF, SWITCHED_ON, TOKENS, Text},
    words::Words,
};
use api::settings::Moment;
use serde_json::{Map, Value};

const OWN: Text = Text("Customized", "Personnalisé");
const NO_CAP: Text = Text("No cap", "Sans plafond");
const NEVER: Text = Text("Never", "Jamais");
const AT_ONCE: Text = Text("Released at once", "Libéré tout de suite");

/// What zero is where it is no number.
const ZERO: [(&str, Text); 7] = [
    ("agentCpuCapPercent", NO_CAP),
    ("threadMemoryCapMb", titles::AUTO),
    ("memoryReserveMb", titles::AUTO),
    ("threadDoneRetentionDays", NEVER),
    ("threadDeletionRetentionDays", NEVER),
    ("storageCleanup.worktreeIdleDays", NEVER),
    ("warmProcessMinutes", AT_ONCE),
];

/// The rules of one kind of conversations are written as those of all of them.
const KINDS: &str = "compactionByType.";
const DELAYS: &str = "transcriptStorage.custom.";

/// One part of a setting, in words.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub name: String,
    /// Nothing for a part of what was off.
    pub was: Option<String>,
    pub is: String,
}

/// All that is not the same, else what it is.
pub fn changes(words: &Words, store: &Store, key: &str, was: &Value, is: &Value) -> Vec<Change> {
    let mut reads = Reads { words, store, all: Vec::new() };
    reads.compare("", key, Some(was), is);
    if reads.all.is_empty() {
        reads.all.push(Change { name: reads.name(key), was: None, is: reads.value(key, is) });
    }
    reads.all
}

struct Reads<'a> {
    words: &'a Words,
    store: &'a Store,
    all: Vec<Change>,
}

impl Reads<'_> {
    /// `of` says of which conversations it is, before the name of each part.
    fn compare(&mut self, of: &str, key: &str, was: Option<&Value>, is: &Value) {
        if was == Some(is) {
            return;
        }
        let kind = key.strip_prefix(KINDS).and_then(compaction::kind);
        // It is off, or it has parts.
        let is_rule = kind.is_some() || matches!(key, "autoCompact" | "cacheKeepalive");
        let was_there = was.is_some_and(|was| !was.is_null());
        if is_rule && (was.is_none() || was_there == is.is_null()) {
            let [off, on] = if kind.is_some() { [INHERITS, OWN] } else { [SWITCHED_OFF, SWITCHED_ON] };
            let said = |is_on| self.words.say(if is_on { on } else { off }).to_string();
            let change =
                Change { name: self.called(of, key), was: was.map(|_| said(was_there)), is: said(!is.is_null()) };
            self.all.push(change);
        }
        let parts = is.as_object().filter(|_| key != "titleModel");
        let Some(parts) = parts else {
            // Its own parts went with the rule.
            if !is_rule {
                let was = was.map(|was| self.value(key, was));
                self.all.push(Change { name: self.called(of, key), was, is: self.value(key, is) });
            }
            return;
        };
        let (of, under) = match kind {
            Some(kind) => (format!("{} › ", self.words.say(kind)), String::new()),
            None => (of.to_string(), format!("{key}.")),
        };
        let had = was.and_then(Value::as_object);
        let gone = had.into_iter().flat_map(Map::keys).filter(|name| !parts.contains_key(*name));
        for name in parts.keys().chain(gone) {
            let key = format!("{under}{name}");
            let part = |all: &Map<String, Value>| all.get(name).cloned().unwrap_or_else(|| unsaid(&key));
            self.compare(&of, &key, had.map(part).as_ref(), &part(parts));
        }
    }

    fn called(&self, of: &str, key: &str) -> String {
        format!("{of}{}", self.name(key))
    }

    fn name(&self, key: &str) -> String {
        let known = match key {
            "autoCompact.moments" => Some(WHEN),
            "worktreeStorage.mode" => names::name("worktreeStorage"),
            "worktreeStorage.directory" => Some(FOLDER_HERE),
            "transcriptStorage.mode" => Some(transcripts::MODE),
            "transcriptStorage.unlinked" => Some(transcripts::ALWAYS),
            "transcriptStorage.custom" => named("transcriptStorage.mode", "custom"),
            _ => {
                let kind = key.strip_prefix(KINDS).and_then(compaction::kind);
                let delay = || key.strip_prefix(DELAYS).and_then(transcripts::delay);
                kind.or_else(delay).or_else(|| names::name(key)).or_else(|| Some(line(key)?.name))
            }
        };
        // One of a newer Boite.
        known.map_or(key, |name| self.words.say(name)).into()
    }

    fn value(&self, key: &str, value: &Value) -> String {
        let words = self.words;
        let number = value.as_u64().and_then(|number| u32::try_from(number).ok());
        let tokens = |number: u32| format!("{} {}", words.short(number.into()), words.say(TOKENS));
        match (key, number) {
            ("titleModel", _) => return titles::chosen(words, self.store, value),
            ("compactionSummary", _) if value.is_null() => return words.say(NATIVE).into(),
            ("autoCompact.tokens", None) => return words.say(SWITCHED_OFF).into(),
            ("autoCompact.cacheExpiryMinTokens", None) => return words.say(ANY_SIZE).into(),
            ("autoCompact.tokens" | "autoCompact.cacheExpiryMinTokens", Some(number)) => return tokens(number),
            ("autoCompact.cacheExpiryMinCacheSeconds", _) => return compaction::lasts(words, number),
            _ if key.starts_with(DELAYS) => return transcripts::when(words, number),
            _ => {}
        }
        self.of_table(key, value, number).unwrap_or_else(|| match value {
            Value::Null => words.say(NONE).into(),
            Value::Bool(is_on) => words.say(if *is_on { SWITCHED_ON } else { SWITCHED_OFF }).into(),
            Value::String(text) if text.is_empty() => words.say(NONE).into(),
            Value::String(text) => named(key, text).map_or(&**text, |text| words.say(text)).into(),
            Value::Array(all) if all.is_empty() => words.say(NONE).into(),
            Value::Array(all) => {
                let said = |one: &Value| match one.as_str() {
                    Some(text) => named(key, text).map_or(text, |text| words.say(text)).into(),
                    None => one.to_string(),
                };
                all.iter().map(said).collect::<Vec<_>>().join(", ")
            }
            // What goes with a choice that was let go: the names of its parts have commas.
            Value::Object(parts) => {
                let said = |(part, value): (&String, &Value)| {
                    let key = format!("{key}.{part}");
                    self.words.set_to(&self.name(&key), &self.value(&key, value))
                };
                parts.iter().map(said).collect::<Vec<_>>().join("\n")
            }
            other => other.to_string(),
        })
    }

    /// What its line says of it: the name of a choice, or a number with what it counts.
    fn of_table(&self, key: &str, value: &Value, number: Option<u32>) -> Option<String> {
        let words = self.words;
        match line(key)?.control {
            Choice(all) => {
                let now = value.to_string();
                all.iter().find(|(is, _)| *is == now).map(|(_, name)| words.say(*name).into())
            }
            Number(.., unit) => {
                let (number, unit) = (number?, words.say(unit));
                if number == 0
                    && let Some((_, name)) = ZERO.iter().find(|(is, _)| *is == key)
                {
                    return Some(words.say(*name).into());
                }
                let is_one = number == 1 || words.french && number == 0;
                Some(match unit {
                    "%" if !words.french => format!("{number}%"),
                    unit if is_one => format!("{number}\u{a0}{}", unit.trim_end_matches('s')),
                    unit => format!("{number}\u{a0}{unit}"),
                })
            }
            _ => None,
        }
    }
}

/// The last line that has this key: one before it may draw what goes with it.
fn line(key: &str) -> Option<&'static Line> {
    CARDS.iter().flat_map(|card| card.lines).rfind(|line| line.key == key)
}

/// What a part is where nobody wrote it.
fn unsaid(key: &str) -> Value {
    match key {
        "autoCompact.cacheExpiryMinTokens" => LEAST_TOKENS.into(),
        "autoCompact.cacheExpiryMinCacheSeconds" => LEAST_SECONDS.into(),
        "transcriptStorage.unlinked" | "backgroundCompaction" => false.into(),
        _ => Value::Null,
    }
}

/// What a page calls one of the choices of a part that has no line.
fn named(key: &str, choice: &str) -> Option<Text> {
    let is = |known: &Value| known == choice;
    match key {
        "worktreeStorage.mode" => match choice {
            "project" => Some(worktrees::IN_PROJECT),
            "shared" => Some(worktrees::SHARED),
            _ => None,
        },
        "transcriptStorage.mode" => {
            transcripts::MODES.iter().find(|(mode, ..)| is(&serde_json::json!(mode))).map(|(_, name, _)| *name)
        }
        "autoCompact.moments" => {
            let mut all = [Moment::TurnEnd, Moment::Background, Moment::CacheExpiry].into_iter();
            all.find(|moment| is(&serde_json::json!(moment))).map(compaction::when)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn told(locale: &str, key: &str, was: Value, is: Value) -> Vec<String> {
        let all = changes(Words::of(locale), &Store::default(), key, &was, &is);
        let was = |was: Option<String>| was.map(|was| format!("{was} -> ")).unwrap_or_default();
        all.into_iter().map(|change| format!("{}: {}{}", change.name, was(change.was), change.is)).collect()
    }

    #[test]
    fn a_change_reads_as_the_page_of_its_setting() {
        for (key, was, is, wanted) in [
            ("shortAnswers", json!(false), json!(true), "Short answers: Off -> On"),
            ("experiment.device-stream", json!(true), json!(false), "Live device stream: On -> Off"),
            ("agentCpuCapPercent", json!(75), json!(0), "CPU cap: 75% -> No cap"),
            ("threadMemoryCapMb", json!(0), json!(2048), "Memory cap per conversation: Automatic -> 2048\u{a0}MB"),
            (
                "warmProcessMinutes",
                json!(1),
                json!(0),
                "Keep an agent loaded after its turn: 1\u{a0}minute -> Released at once",
            ),
            ("agentBotCreation", json!("ask"), json!("free"), "Create mochis: Ask first -> Without asking"),
            (
                "titleModel",
                json!(null),
                json!({ "providerId": "claude", "model": "haiku" }),
                "Title model: Automatic -> haiku · claude",
            ),
            (
                "compactionSummary",
                json!(null),
                json!("Keep the paths."),
                "Claude summary instructions: Native summary prompt -> Keep the paths.",
            ),
            (
                "publicUrl",
                json!(null),
                json!("https://boite.example.com"),
                "Public HTTPS address: None -> https://boite.example.com",
            ),
            ("autoUpdateHarnesses", json!(false), json!(true), "Update agents automatically: Off -> On"),
            (
                "browserOrigins",
                json!(["https://a.example", "https://b.example"]),
                json!(["https://a.example"]),
                "Allowed browser origins: https://a.example, https://b.example -> https://a.example",
            ),
            ("ofANewerBoite", json!(1), json!(2), "ofANewerBoite: 1 -> 2"),
            // Another window may have changed it since it was asked.
            ("shortAnswers", json!(false), json!(false), "Short answers: Off"),
            (
                "autoCompact",
                json!({ "tokens": null, "moments": ["cache-expiry"] }),
                json!({ "moments": ["cache-expiry"] }),
                "Automatic compaction: Idle moments: Before the prompt cache expires",
            ),
        ] {
            assert_eq!(told("en", key, was, is), [wanted]);
        }
        assert_eq!(
            told("fr", "threadDoneRetentionDays", json!(1), json!(30)),
            ["Supprimer les conversations terminées après: 1\u{a0}jour -> 30\u{a0}jours"]
        );
    }

    /// Only what is not the same is said, and a rule that begins says all that it does.
    #[test]
    fn a_setting_of_several_parts_says_those_that_change() {
        let rule = |tokens: Value| json!({ "tokens": tokens, "moments": ["cache-expiry"] });
        assert_eq!(
            told("en", "autoCompact", rule(json!(null)), rule(json!(200_000))),
            ["Token limit: Off -> 200K tokens"]
        );
        assert_eq!(told("en", "autoCompact", rule(json!(null)), json!(null)), ["Automatic compaction: On -> Off"]);
        let mut least = rule(json!(null));
        least["cacheExpiryMinTokens"] = json!(null);
        assert_eq!(
            told("en", "autoCompact", rule(json!(null)), least),
            ["Smallest context compacted before the cache expires: 100K tokens -> Any size"]
        );
        assert_eq!(
            told("en", "autoCompact", json!(null), rule(json!(200_000))),
            [
                "Automatic compaction: Off -> On",
                "Token limit: 200K tokens",
                "Idle moments: Before the prompt cache expires"
            ]
        );
        let own = json!({ "agent": { "autoCompact": null, "backgroundCompaction": true } });
        assert_eq!(
            told("en", "compactionByType", json!({}), own),
            [
                "Conversations: Uses the common settings. -> Customized",
                "Conversations › Automatic compaction: Off",
                "Conversations › Background compaction: On",
            ]
        );
        let clean = |days: u32| json!({ "worktreeKeepWhen": "uncommitted-changes", "worktreeIdleDays": days });
        assert_eq!(
            told("en", "storageCleanup", clean(14), clean(0)),
            ["Clean worktrees unused for: 14\u{a0}days -> Never"]
        );
        let shared = json!({ "mode": "shared", "directory": "/work" });
        assert_eq!(
            told("en", "worktreeStorage", json!({ "mode": "project", "directory": null }), shared),
            ["Storage location: In each project -> One shared folder", "Folder on this machine: None -> /work"]
        );
        let mode = json!({ "mode": "custom", "custom": { "idleCompactDays": 30, "deletedCompactDays": 0, "deletedEraseDays": null } });
        assert_eq!(
            told("en", "transcriptStorage", mode.clone(), json!({ "mode": "classic" })),
            [
                "As it ages: Custom -> Classic",
                "Custom: Quiet conversation, compacted: 30 days\nDeleted conversation, compacted: at once\n\
                 Deleted conversation, erased: never -> None",
            ]
        );
        assert_eq!(
            told("en", "transcriptStorage", json!({ "mode": "classic" }), mode),
            [
                "As it ages: Classic -> Custom",
                "Quiet conversation, compacted: 30 days",
                "Deleted conversation, compacted: at once",
                "Deleted conversation, erased: never",
            ]
        );
    }
}
