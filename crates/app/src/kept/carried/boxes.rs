//! What was written in the boxes and not sent. The app gave it to the core as it was typed: only what the core never had
//! is looked for here.

use super::rest::{BOXES, Carried};
use api::{
    ProjectId,
    composer::{Choice, Draft, Key, Section},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The words of a box.
#[derive(Debug, PartialEq)]
pub struct Left {
    pub key: Key,
    /// Empty where the core had it already.
    pub text: String,
    /// The prompts that waited there, and that the core never had.
    pub waited: Vec<String>,
    /// Of a conversation that does not exist yet.
    pub draft: Option<Draft>,
    pub choice: Option<Choice>,
}

/// The boxes of one section, by the id of each.
type Of = BTreeMap<(String, String), Value>;

impl Carried {
    /// Those of this computer. They do not wait any longer.
    pub fn boxes(&mut self) -> Vec<Left> {
        self.boxes_of(|carried, of| super::is_local(&of[0]) && carried.is_own(&of[2]))
    }

    /// The same of the machine that has this address, this name and this folder.
    pub(super) fn boxes_of(&mut self, is_it: impl Fn(&Self, &Value) -> bool) -> Vec<Left> {
        let (mut whole, mut lines, mut known) = (Value::Null, Vec::new(), Value::Null);
        for key in self.rest.keys().filter(|key| key.starts_with(BOXES)).cloned().collect::<Vec<_>>() {
            let Some(part) = self.part(&key, &is_it) else { continue };
            let read = self.take(&key).and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
            match &*part {
                "" => whole = read,
                ":composer" => known = read,
                line => lines.extend(line.strip_prefix(":entry:").map(|of| (of.to_string(), read))),
            }
        }
        boxes(&whole, lines).into_iter().filter_map(|(of, value)| left(of, &value, &known["entries"])).collect()
    }

    /// What a key says after the machine, when it is that one.
    fn part(&self, key: &str, is_it: impl Fn(&Self, &Value) -> bool) -> Option<String> {
        let key = key.strip_prefix(BOXES)?;
        let mut parts = serde_json::Deserializer::from_str(key).into_iter::<Value>();
        let of = parts.next()?.ok()?;
        is_it(self, &of).then(|| key[parts.byte_offset()..].into())
    }
}

/// The whole that was written at once, under what was written one by one since.
fn boxes(whole: &Value, lines: Vec<(String, Value)>) -> Of {
    let mut all = Of::new();
    for section in ["inputs", "drafts"] {
        let of = whole[section].as_object().into_iter().flatten();
        all.extend(of.map(|(id, value)| ((section.into(), id.clone()), value.clone())));
    }
    let at = |value: &Value| value["updatedAt"].as_f64();
    let since = at(whole).unwrap_or_default();
    for (of, line) in lines {
        let Ok(of) = serde_json::from_str::<(String, String)>(&of) else { continue };
        if at(&line).is_none_or(|at| at <= since) {
            continue;
        }
        match line.get("value") {
            Some(Value::Null) => drop(all.remove(&of)),
            Some(value) => drop(all.insert(of, value.clone())),
            None => {}
        }
    }
    all
}

fn left((section, id): (String, String), value: &Value, known: &Value) -> Option<Left> {
    let known = &known[json!([section, id]).to_string()];
    let key = Key { section: Section::deserialize(Value::from(section)).ok()?, id };
    let is_draft = key.section == Section::Drafts;
    let input = if is_draft { &value["input"] } else { value };
    let text = input["text"].as_str().unwrap_or_default();
    let has = |id: &Value| known["ids"].as_array().is_some_and(|ids| ids.contains(id));
    let waited = input["queued"].as_array().into_iter().flatten().filter(|item| !has(&item["id"]));
    let waited: Vec<_> = waited.filter_map(|item| item["text"].as_str().map(str::to_string)).collect();
    let is_known = known["revision"].as_u64() > Some(0) && known["box"] == sign(text, input["editing"].as_str());
    let text = if is_known { String::new() } else { text.to_string() };
    if text.trim().is_empty() && waited.is_empty() {
        return None;
    }
    let draft = if is_draft { Some(draft(&value["draft"])?) } else { None };
    Some(Left { key, text, waited, draft, choice: Choice::deserialize(&value["choice"]).ok() })
}

fn draft(saved: &Value) -> Option<Draft> {
    let project_id = match &saved["projectId"] {
        Value::Null if saved.is_object() => None,
        project => Some(project.as_str()?.parse::<ProjectId>().ok()?),
    };
    let more = Map::from_iter(saved.get("createdAt").map(|at| ("createdAt".to_string(), at.clone())));
    Some(Draft { project_id, worktree: saved["worktree"] == true, incognito: None, more })
}

/// What the app knew a box without files by, once the core had it.
fn sign(text: &str, editing: Option<&str>) -> String {
    let box_of = json!([text, [], [], editing]).to_string();
    let (mut one, mut two) = (0xdead_beef_u32, 0x41c6_ce57_u32);
    for unit in box_of.encode_utf16().map(u32::from) {
        one = (one ^ unit).wrapping_mul(2_654_435_761);
        two = (two ^ unit).wrapping_mul(1_597_334_677);
    }
    let mixed = |one: u32, two: u32| {
        (one ^ (one >> 16)).wrapping_mul(2_246_822_507) ^ (two ^ (two >> 13)).wrapping_mul(3_266_489_909)
    };
    let one = mixed(one, two);
    format!("{:08x}{one:08x}", mixed(two, one))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_the_sign_that_the_app_gave_it() {
        // Said by the function of the app itself.
        assert_eq!(sign("", None), "c3b17f6abff4ab8a");
        assert_eq!(sign("Été\n\"deux\" 🚲", None), "1ff89a72d06ae4ed");
    }
}
