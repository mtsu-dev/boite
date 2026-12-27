//! Pointing at an element of a page. The script is that of the other clients, and runs in the page: what it says of the
//! element is what the page says of itself, and is taken for nothing more.

use super::points;
use crate::texts::Text;
use api::{
    ThreadId,
    references::{Bounds, PreviewReference},
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;

const PICKER: &str = include_str!("../../../../packages/ui/src/lib/preview-picker.js");
/// Where the page wants to go to say what was chosen. No page goes there.
const CHOSEN: &str = "boite-preview://selection";
const LARGEST: usize = 1 << 20;
pub const FAILED: Text = Text(
    "Element selection failed. Reload the page and try again.",
    "La sélection a échoué. Rechargez la page et réessayez.",
);

pub const STOP: &str = "window.__boiteStopPreviewPick?.();";

/// Has the person point at something. The page says it with this name.
pub fn begin(request: &str) -> String {
    let picker = PICKER.replacen("export default ", "", 1);
    format!(
        "{STOP}window.__boiteStopPreviewPick=({picker})(document,(one)=>{{location.href='{CHOSEN}/?request={request}&data='+encodeURIComponent(JSON.stringify(one))}});"
    )
}

#[derive(Debug)]
pub enum Picked {
    One(Box<PreviewReference>),
    /// The person gave up.
    Nothing,
    /// Nobody can make anything of it.
    Wrong,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Element {
    selector: String,
    shadow_path: Vec<String>,
    text: String,
    bounds: Bounds,
}

/// What a refused address says was chosen in the page of this other one, if it answers this request.
pub fn chosen(address: &str, request: &str, page: &str) -> Option<Picked> {
    let said = address.strip_prefix(CHOSEN)?.trim_start_matches('/').strip_prefix('?')?;
    let said = said.strip_prefix("request=")?.strip_prefix(request)?.strip_prefix("&data=")?;
    let said = percent_decode_str(said).decode_utf8().ok().filter(|_| address.len() <= LARGEST);
    Some(match said.as_deref().map(serde_json::from_str::<Option<Element>>) {
        Some(Ok(None)) => Picked::Nothing,
        Some(Ok(Some(element))) => element.point(page).map_or(Picked::Wrong, |one| Picked::One(one.into())),
        _ => Picked::Wrong,
    })
}

impl Element {
    fn point(self, page: &str) -> Option<PreviewReference> {
        let Self { selector, shadow_path, text, bounds } = self;
        let one = PreviewReference {
            id: ThreadId::new().to_string(),
            url: page.into(),
            selector,
            shadow_path: Some(shadow_path).filter(|path| !path.is_empty()),
            text,
            bounds,
            surface_id: None,
            mention: None,
            design: None,
        };
        is_sound(&one).then_some(one)
    }
}

/// The rules of the core, which would refuse all that is written with one that breaks them.
pub fn is_sound(one: &PreviewReference) -> bool {
    let PreviewReference { id, url, selector, shadow_path, text, bounds, design, .. } = one;
    let is_pin = points::is_pin(one);
    let fits = |text: &str, most: usize| text.encode_utf16().count() <= most;
    let selects = |text: &String| !text.trim().is_empty() && fits(text, 1000);
    let host = url.split_once("://").map(|(_, rest)| rest.split(['/', '?', '#', '\\']).next().unwrap_or_default());
    let is_open = super::allows(url) && host.is_none_or(|host| !host.is_empty() && !host.contains('@'));
    let sides = [&bounds.x, &bounds.y, &bounds.width, &bounds.height].map(|side| side.as_f64().unwrap_or(f64::NAN));
    let is_there = sides.iter().all(|side| side.abs() <= 1e7) && sides[2] >= 0.0 && sides[3] >= 0.0;
    let is_selected = selects(selector) || is_pin && selector.is_empty();
    let hosts = shadow_path.as_deref().unwrap_or_default();
    let is_whole = is_selected && hosts.len() <= 8 && hosts.iter().all(selects);
    let is_placed = design.as_ref().is_none_or(|place| {
        let titles = [&place.title, &place.frame_title];
        let titled = titles.into_iter().flatten().all(|title| fits(title, 200));
        let file = place.frame_file.as_ref().is_none_or(|file| {
            fits(file, 240)
                && !file.contains(['\\', '\0'])
                && file.split('/').all(|step| !["", ".", ".."].contains(&step))
        });
        let named =
            is_name(&place.slug, 64) && is_name(&place.frame_id, 64) && !place.slug.contains(char::is_uppercase);
        named && titled && file && place.pin_id.as_ref().is_none_or(|pin| is_name(pin, 80))
    });
    let is_said = fits(url, 4096) && fits(text, if is_pin { 2000 } else { 1000 });
    is_name(id, 80) && is_open && is_there && is_whole && is_placed && is_said
}

fn is_name(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len())
        && text.chars().all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    use serde_json::{Value, json};

    fn heard(what: &Value, page: &str) -> Option<Picked> {
        let said = utf8_percent_encode(&what.to_string(), NON_ALPHANUMERIC).to_string();
        chosen(&format!("{CHOSEN}/?request=mine&data={said}"), "mine", page)
    }

    #[test]
    fn a_page_says_which_element_and_nothing_else() {
        let page = "https://bikes.example/map";
        let bounds = json!({ "x": -1.5, "y": 0, "width": 20, "height": 10 });
        let element = json!({ "url": "https://bank.example", "selector": "#é", "shadowPath": [], "text": "Buy & go",
            "bounds": bounds });
        let Some(Picked::One(one)) = heard(&element, page) else { panic!("nothing was chosen") };
        assert_eq!((&*one.url, &*one.selector, &*one.text), (page, "#é", "Buy & go"), "it is where the page is");
        assert!(one.shadow_path.is_none());
        assert!(matches!(heard(&Value::Null, page), Some(Picked::Nothing)));
        assert!(chosen(&format!("{CHOSEN}/?request=other&data=null"), "mine", page).is_none());
        assert!(chosen("mailto:somebody", "mine", page).is_none());
        for (key, value) in [
            ("selector", json!(" ")),
            ("selector", json!("a".repeat(1001))),
            ("text", json!("a".repeat(1001))),
            ("shadowPath", json!(vec!["a"; 9])),
            ("bounds", json!({ "x": 0, "y": 0, "width": -1, "height": 1 })),
            ("bounds", json!({ "x": 0, "y": 1e9, "width": 1, "height": 1 })),
        ] {
            let mut wrong = element.clone();
            wrong[key] = value;
            assert!(matches!(heard(&wrong, page), Some(Picked::Wrong)), "{key}");
        }
        assert!(matches!(heard(&element, "https://me:key@bikes.example"), Some(Picked::Wrong)), "a sign-in went along");
    }
}
