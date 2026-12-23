//! The page as its frame gets it: the policy, the theme and the kit of the app come before anything of its own.

use crate::markup::tags;

/// Scripts and styles are its own, pictures and fonts are in it: it loads nothing and calls nobody.
pub const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; \
    media-src data: blob:; font-src data:; form-action 'none'; base-uri 'none'";

/// The page as it is shown: the policy, the theme and the kit at the start of its head, on the line that opens it, so
/// that an error still names the line of the file.
pub fn whole(page: &str) -> String {
    let one_line = |text: &str| text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let tags = tags(page);
    let has = |attribute: &str, wanted: &str| {
        tags.iter()
            .filter(|tag| tag.name == "meta")
            .flat_map(|tag| &tag.attributes)
            .any(|(name, at)| name == attribute && page[at.clone()].to_lowercase().contains(wanted))
    };
    let head = [
        if has("charset", "") { "" } else { "<meta charset=\"utf-8\">" },
        &format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">"),
        if has("name", "viewport") {
            ""
        } else {
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
        },
        &format!("<style id=\"boite-view-theme\">{}</style>", one_line(include_str!("theme.css"))),
        &format!("<style id=\"boite-view-kit\">{}</style>", one_line(include_str!("kit.css"))),
        &format!("<script>{}</script>", one_line(include_str!("page.js"))),
    ]
    .concat();
    let start = page.trim_start();
    let doctype = start.get(..9).filter(|start| start.eq_ignore_ascii_case("<!doctype")).and_then(|_| page.find('>'));
    let after = |name: &str| tags.iter().find(|tag| tag.name == name).map(|tag| tag.at.end);
    let (at, head) = match (after("head"), after("html").or(doctype.map(|end| end + 1))) {
        (Some(at), _) => (at, head),
        (None, at) => (at.unwrap_or_default(), format!("<head>{head}</head>")),
    };
    // Without a doctype a page is as tall as its frame, and could never say its own height.
    let lead = if doctype.is_some() { "" } else { "<!doctype html>" };
    [lead, &page[..at], &head, &page[at..]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_of_the_app_comes_first_in_the_head() {
        for (page, before, after) in [
            ("<p>a</p>", "<!doctype html><head><meta charset", "</head><p>a</p>"),
            ("<!DOCTYPE html>\n<p>a</p>", "<!DOCTYPE html><head><meta charset", "</head>\n<p>a</p>"),
            (
                "<!doctype html><html lang=en><head><title>T</title></head>",
                "<!doctype html><html lang=en><head><meta charset",
                "</script><title>T</title></head>",
            ),
            (
                "<html><meta charset=utf-8>",
                "<!doctype html><html><head><meta http-equiv",
                "</head><meta charset=utf-8>",
            ),
        ] {
            let whole = whole(page);
            assert!(whole.starts_with(before) && whole.ends_with(after), "{page}: {whole}");
            assert_eq!(whole.matches('\n').count(), page.matches('\n').count(), "the lines stay where they were");
        }
    }
}
