//! What a page of Douane says of its accounts, field by field: a row that breaks its form is left out, and a text is
//! no longer than what a screen can show.

use crate::{
    attachments::{measure, reader},
    token,
};
use api::{
    Time,
    accounts::Window,
    gateway::{Display, EntryStatus, LogoImage, Pool, PoolCredit, PoolEntry},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::ImageFormat;
use serde_json::Value;
use std::collections::BTreeMap;

/// What a gateway can have of each before the rest is left out.
const POOLS: usize = 32;
const ENTRIES: usize = 1024;
const LINES: usize = 16;
/// The longest address of an image, and its longest side: a few kilobytes of pixels can unfold to gigabytes.
const IMAGE: usize = 48 << 10;
const SIDE: u32 = 2048;
/// What an older one gives as the error of an account that is only used up.
const SPENT: [&str; 2] = ["upstream quota exceeded", "websocket upstream quota exceeded"];

/// What this machine knows that the page does not say.
pub struct Reader<'a> {
    /// The moment a date names.
    pub moment: &'a dyn Fn(&str) -> Option<Time>,
    /// The name of an agent of this machine.
    pub name: &'a dyn Fn(&str) -> Option<String>,
}

fn word(value: &Value, most: usize) -> Option<String> {
    let text: String = value.as_str()?.chars().map(|c| if c.is_ascii_control() { ' ' } else { c }).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(most).collect())
}

fn is_id(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    text.len() <= 32 && text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(is_plain)
}

/// Whether every client can draw what an address holds, and for a small price.
fn is_image(address: &&str) -> bool {
    let parts = address.strip_prefix("data:image/").and_then(|rest| rest.split_once(";base64,"));
    let Some((kind, data)) = parts.filter(|_| address.len() <= IMAGE) else { return false };
    let Ok(bytes) = BASE64_STANDARD.decode(data) else { return false };
    let format = reader(&bytes).ok().and_then(|reader| reader.format());
    match (kind, format) {
        // A client looks at the bytes: these must not be pixels under the name of shapes.
        ("svg+xml", None) => !bytes.is_empty(),
        ("png", Some(ImageFormat::Png)) | ("webp", Some(ImageFormat::WebP)) => {
            measure(data).is_some_and(|(width, height)| width.max(height) <= SIDE)
        }
        _ => false,
    }
}

/// The logo of a pool, by what stands for its images.
fn logo(row: &Value) -> Option<(String, LogoImage)> {
    let image = |theme: &str| row["logo"][theme].as_str().filter(is_image).map(String::from);
    let dark = image("dark")?;
    let light = image("light").filter(|light| *light != dark);
    let mut version = token::hash(format!("{dark} {}", light.as_deref().unwrap_or_default()));
    version.truncate(16);
    Some((version, LogoImage { dark, light }))
}

/// Those of a page, each once.
pub fn logos(said: &Value) -> BTreeMap<String, LogoImage> {
    said["providers"].as_array().into_iter().flatten().filter_map(logo).collect()
}

/// The first `most` rows that read, each of its own `id`.
fn rows<T>(from: &Value, most: usize, read: impl Fn(&Value) -> Option<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut found: Vec<T> = Vec::new();
    for row in from.as_array().into_iter().flatten() {
        if found.len() == most {
            break;
        }
        if let Some(row) = read(row).filter(|row| found.iter().all(|other| id(other) != id(row))) {
            found.push(row);
        }
    }
    found
}

impl Reader<'_> {
    pub fn when(&self, value: &Value) -> Option<Time> {
        value.as_str().and_then(self.moment)
    }

    /// `before` is what was known: an account whose reading failed keeps what it last said.
    pub fn pools(&self, said: &Value, before: &[Pool]) -> Vec<Pool> {
        let mut room = ENTRIES;
        let mut pools = rows(&said["providers"], POOLS, |row| self.pool(row), |pool| &pool.provider_id);
        for pool in &mut pools {
            pool.entries.truncate(room);
            room -= pool.entries.len();
            let known = before.iter().find(|known| known.provider_id == pool.provider_id);
            let Some(known) = known.filter(|known| known.display == pool.display) else { continue };
            for entry in &mut pool.entries {
                if let Some(before) = known.entries.iter().find(|before| before.id == entry.id) {
                    keep(entry, before);
                }
            }
        }
        pools
    }

    fn pool(&self, row: &Value) -> Option<Pool> {
        let provider_id = row["provider"].as_str().filter(|id| is_id(id))?.to_string();
        let display = if row["display"] == "average" { Display::Average } else { Display::Accounts };
        let name = word(&row["name"], 80).or_else(|| (self.name)(&provider_id));
        Some(Pool {
            name: name.unwrap_or_else(|| provider_id.clone()),
            logo: logo(row).map(|(version, _)| version),
            display,
            entries: rows(&row["entries"], ENTRIES, |row| self.entry(row, display), |entry| &entry.id),
            provider_id,
        })
    }

    fn entry(&self, row: &Value, display: Display) -> Option<PoolEntry> {
        let windows = rows(&row["windows"], LINES, |row| self.window(row), |window| &window.id);
        let credits = rows(&row["credits"], LINES, |row| self.credit(row), |credit| &credit.id);
        let status = api::from_value(&row["status"]).unwrap_or_default();
        let legacy = word(&row["error"], 300);
        let read = row.get("read_error");
        let is_spent = status == EntryStatus::Cooldown && legacy.as_deref().is_some_and(|error| SPENT.contains(&error));
        let error = match read {
            // A `null` says that the reading itself did not fail.
            Some(read) => word(read, 300),
            None => legacy.clone().filter(|_| !is_spent),
        };
        let is_old = read.is_none() && (is_spent || status == EntryStatus::Error);
        // The mean of a pool stands when any of its accounts could be read.
        let is_known = display == Display::Average && !(windows.is_empty() && credits.is_empty());
        Some(PoolEntry {
            id: word(&row["id"], 160)?,
            label: word(&row["label"], 200)?,
            plan: word(&row["plan"], 120),
            accounts: row["accounts"].as_u64().map_or(1, |count| count.clamp(1, 100_000) as u32),
            status,
            error: error.filter(|_| !is_known),
            status_reason: match row.get("status_reason") {
                Some(reason) => Some(word(reason, 300)),
                None => is_old.then_some(legacy),
            },
            retry_at: row.get("retry_at").map(|at| word(at, 64).filter(|_| self.when(at).is_some())),
            updated_at: self.when(&row["updated_at"]),
            windows,
            credits,
        })
    }

    fn window(&self, row: &Value) -> Option<Window> {
        let percent = |name: &str| row[name].as_f64().map(|share| share.clamp(0.0, 100.0));
        let id = word(&row["id"], 80)?;
        Some(Window {
            label: word(&row["label"], 80).unwrap_or_else(|| id.clone()),
            id,
            used_percent: percent("used_percent").or_else(|| Some(100.0 - percent("remaining_percent")?))?,
            resets_at: self.when(&row["reset_at"]),
            duration_ms: None,
            primary: (row["primary"] == true).then_some(true),
            // It is a share already. Anything else says something else.
            outside_percent: row["outside_percent"].as_f64().filter(|share| (0.0..=100.0).contains(share)),
        })
    }

    fn credit(&self, row: &Value) -> Option<PoolCredit> {
        let id = word(&row["id"], 80)?;
        Some(PoolCredit {
            label: word(&row["label"], 80).unwrap_or_else(|| id.clone()),
            id,
            unit: word(&row["unit"], 24),
            remaining: row["remaining"].as_f64(),
            limit: row["limit"].as_f64(),
            used: row["used"].as_f64(),
            resets_at: self.when(&row["reset_at"]),
        })
    }
}

/// What it knew before it failed is old, not gone. It keeps its date too, for an error is not a reading.
fn keep(entry: &mut PoolEntry, before: &PoolEntry) {
    if entry.error.is_none() && entry.status != EntryStatus::Error {
        return;
    }
    let (no_windows, no_credits) = (entry.windows.is_empty(), entry.credits.is_empty());
    let kept = no_windows && !before.windows.is_empty() || no_credits && !before.credits.is_empty();
    if kept {
        entry.updated_at = entry.updated_at.filter(|_| !(no_windows && no_credits)).or(before.updated_at);
    }
    if no_windows {
        entry.windows.clone_from(&before.windows);
    }
    if no_credits {
        entry.credits.clone_from(&before.credits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, codecs::webp::WebPEncoder};
    use serde_json::json;

    fn read(said: &Value, before: &[Pool]) -> Vec<Pool> {
        let moment = |text: &str| text.parse().ok().map(Time);
        let name = |id: &str| (id == "codex").then(|| "Codex CLI".to_string());
        Reader { moment: &moment, name: &name }.pools(said, before)
    }

    fn page(entries: &Value) -> Value {
        json!({ "providers": [{ "provider": "codex", "display": "accounts", "entries": entries }] })
    }

    #[test]
    fn a_row_that_breaks_its_form_is_left_out_and_the_others_are_bounded() {
        let long = format!("Codex\u{0} {}", "n".repeat(400));
        let pools = read(
            &json!({ "providers": [
                { "provider": "bad provider id", "entries": [{ "id": "a", "label": "A" }] },
                { "provider": "codex", "display": "sideways", "entries": [
                    { "id": "no-label" },
                    { "id": "x", "label": long, "accounts": -3, "status": "exploded", "error": "e".repeat(900), "windows": [
                        { "id": "primary", "label": "Weekly", "used_percent": 180, "reset_at": "no date", "primary": "yes" },
                        { "id": "missing" },
                        { "id": "left", "remaining_percent": 25, "primary": true, "outside_percent": 140 },
                        { "id": "left", "remaining_percent": 50 },
                    ], "credits": [{ "id": "c", "remaining": "12", "reset_at": "9" }] },
                    { "id": "x", "label": "duplicate" },
                ] },
                { "provider": "codex", "entries": [] },
            ] }),
            &[],
        );
        assert_eq!(pools.len(), 1);
        assert_eq!((&*pools[0].name, pools[0].display, pools[0].entries.len()), ("Codex CLI", Display::Accounts, 1));
        let entry = &pools[0].entries[0];
        assert_eq!((entry.label.len(), entry.accounts, entry.status), (200, 1, EntryStatus::Ready));
        assert_eq!(entry.error.as_ref().map(String::len), Some(300));
        assert!(!entry.label.contains('\u{0}'));
        let windows: Vec<_> =
            entry.windows.iter().map(|w| (&*w.id, w.used_percent, w.primary, w.outside_percent)).collect();
        assert_eq!(windows, [("primary", 100.0, None, None), ("left", 75.0, Some(true), None)]);
        assert_eq!((entry.credits[0].remaining, entry.credits[0].resets_at), (None, Some(Time(9))));
    }

    #[test]
    fn a_pool_has_the_logo_that_the_page_gives_it() {
        let png = |kind: &str, side: u32| {
            let mut head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            head.extend([side.to_be_bytes(); 2].concat());
            format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(head))
        };
        let webp = |side: u32| {
            let (mut file, pixels) = (Vec::new(), vec![0; side as usize * 4]);
            WebPEncoder::new_lossless(&mut file).encode(&pixels, side, 1, ExtendedColorType::Rgba8).unwrap();
            format!("data:image/webp;base64,{}", BASE64_STANDARD.encode(file))
        };
        let (svg, fine) = ("data:image/svg+xml;base64,PHN2Zy8+", png("png", SIDE));
        let row = |id: &str, logo: Value| json!({ "provider": id, "name": id, "logo": logo, "entries": [] });
        let long = format!("{svg}{}", "A".repeat(IMAGE));
        let said = json!({ "providers": [
            row("both", json!({ "dark": svg, "light": fine })),
            row("one", json!({ "dark": svg })),
            row("same", json!({ "dark": svg, "light": svg })),
            row("half", json!({ "dark": svg, "light": "https://example.com/logo.png" })),
            row("none", Value::Null),
            row("away", json!({ "dark": "https://example.com/logo.png" })),
            row("words", json!({ "dark": "data:image/svg+xml;utf8,<svg/>" })),
            row("long", json!({ "dark": long })),
            row("large", json!({ "dark": png("png", SIDE + 1) })),
            row("hidden", json!({ "dark": png("svg+xml", 8) })),
            row("other", json!({ "dark": png("webp", 8) })),
            row("webp", json!({ "dark": webp(SIDE) })),
            row("wide", json!({ "dark": webp(SIDE + 1) })),
            json!({ "provider": "older", "entries": [] }),
        ] });
        let (pools, logos) = (read(&said, &[]), logos(&said));
        let of = |id: &str| pools.iter().find(|pool| pool.provider_id == id).unwrap().logo.as_ref();
        let image = |light: Option<&str>| LogoImage { dark: svg.into(), light: light.map(String::from) };
        assert_eq!(logos[of("both").unwrap()], image(Some(&fine)));
        assert_eq!(logos[of("one").unwrap()], image(None));
        assert_eq!([of("same"), of("half")], [of("one"); 2], "the same image is one");
        assert_eq!(logos[of("webp").unwrap()].dark, webp(SIDE));
        assert_eq!((logos.len(), of("one").unwrap().len()), (3, 16));
        let left = ["none", "away", "words", "long", "large", "hidden", "other", "wide", "older"];
        assert_eq!(left.map(of), [None; 9]);
    }

    #[test]
    fn all_the_pools_share_the_room_there_is_for_accounts() {
        let entries: Vec<_> = (0..1050).map(|n| json!({ "id": format!("e{n}"), "label": "E" })).collect();
        let more =
            (0..40).map(|n| json!({ "provider": format!("more-{n}"), "entries": [{ "id": "a", "label": "A" }] }));
        let first = json!({ "provider": "first", "entries": entries });
        let all: Vec<_> = [first].into_iter().chain(more).collect();
        let pools = read(&json!({ "providers": all }), &[]);
        assert_eq!((pools.len(), pools[0].entries.len()), (POOLS, ENTRIES));
        assert!(pools[1..].iter().all(|pool| pool.entries.is_empty()));
    }

    #[test]
    fn an_account_that_rests_has_not_failed_and_one_that_failed_keeps_what_it_said() {
        let good = json!({ "id": "a", "label": "A", "updated_at": "5", "windows": [{ "id": "w", "used_percent": 11 }],
            "credits": [{ "id": "c", "remaining": 4 }] });
        let with = |more: Value| {
            let mut row = good.clone();
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            page(&json!([row]))
        };
        let spent = SPENT[1];
        let old = read(&with(json!({ "status": "cooldown", "error": spent })), &[]).remove(0).entries.remove(0);
        assert_eq!((old.error, old.status_reason), (None, Some(Some(spent.into()))));
        let other = json!({ "status": "cooldown", "error": "no answer", "retry_at": "never" });
        let other = read(&with(other), &[]).remove(0).entries.remove(0);
        assert_eq!(
            (other.error.as_deref(), other.status_reason, other.retry_at),
            (Some("no answer"), None, Some(None))
        );

        let before = read(&page(&json!([good])), &[]);
        let failed = json!({ "read_error": "it failed", "windows": [], "credits": [], "updated_at": null });
        let failed = read(&with(failed), &before).remove(0).entries.remove(0);
        assert_eq!((&failed.windows, &failed.credits), (&before[0].entries[0].windows, &before[0].entries[0].credits));
        assert_eq!((failed.error.as_deref(), failed.updated_at), (Some("it failed"), Some(Time(5))));
        let fine = json!({ "error": "old words", "read_error": null, "status_reason": null, "windows": [] });
        let fine = read(&with(fine), &before).remove(0).entries.remove(0);
        assert_eq!((fine.error, fine.status_reason, fine.windows.len()), (None, Some(None), 0));
    }
}
