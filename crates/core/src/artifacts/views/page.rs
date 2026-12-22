//! A page an agent wrote, made whole. What it names on the disk goes into it, what it cannot have is a problem to fix,
//! and the look of the app comes with it, under a policy that lets nothing in or out.

use super::super::web;
use crate::{
    files,
    markup::{Tag, tags, without_comments},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use percent_encoding::percent_decode_str;
use std::{fs, ops::Range, path::Path};

/// What a page may weigh with everything in it.
pub const HEAVIEST: usize = 4 << 20;
/// Scripts and styles are its own, pictures and fonts are in it: it loads nothing and calls nobody.
pub const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; \
    media-src data: blob:; font-src data:; form-action 'none'; base-uri 'none'";

/// How many problems are told at once.
const TOLD: usize = 12;
/// The tags that load something as the page opens, the attributes that say what, and those whose value is a style.
const LOADING: [&str; 13] = [
    "img", "image", "source", "video", "audio", "track", "script", "link", "use", "input", "iframe", "embed", "object",
];
const ADDRESSES: [&str; 5] = ["src", "href", "xlink:href", "poster", "data"];
const STYLES: [&str; 10] =
    ["style", "fill", "stroke", "mask", "clip-path", "filter", "marker-start", "marker-mid", "marker-end", "cursor"];
#[derive(Default)]
pub struct Built {
    pub html: String,
    /// Why it cannot be shown, each with its line.
    pub problems: Vec<String>,
    /// What would make it look more like the app.
    pub advice: Vec<String>,
}

/// The page with every file it names in it. They are looked for from `folder`, and stay inside `cwd`.
pub fn build(source: &str, folder: &Path, cwd: &Path) -> Built {
    let mut page = Page { source, folder, cwd, room: HEAVIEST, problems: vec![], colors: vec![], fonts: vec![] };
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    let mut scheme = false;
    for tag in tags(source) {
        for (name, at) in &tag.attributes {
            let value = &source[at.clone()];
            if STYLES.contains(&&**name) {
                edits.push((at.clone(), page.style(value, folder, at.start, true)));
            } else if ADDRESSES.contains(&&**name) && LOADING.contains(&&*tag.name) {
                edits.extend(page.embed(&tag, at, value.trim()));
            }
            scheme |= tag.name == "meta" && name == "name" && value.eq_ignore_ascii_case("color-scheme");
        }
        if tag.name == "style" {
            let style = &source[tag.body.clone()];
            scheme |= style.contains("color-scheme:");
            edits.push((tag.body.clone(), page.style(style, folder, tag.body.start, false)));
        }
    }
    let (mut html, mut from) = (String::new(), 0);
    for (at, text) in edits {
        // A script that is replaced whole takes its attributes along.
        if at.start >= from {
            html += &source[from..at.start];
            html += &text;
            from = at.end;
        }
    }
    html += &source[from..];
    let advice = page.advice(scheme);
    Built { html, problems: page.problems, advice }
}

struct Page<'a> {
    source: &'a str,
    folder: &'a Path,
    cwd: &'a Path,
    /// How much more fits in it.
    room: usize,
    problems: Vec<String>,
    colors: Vec<String>,
    fonts: Vec<String>,
}

impl Page<'_> {
    fn problem(&mut self, at: usize, what: &str) {
        if self.problems.len() < TOLD {
            let line = self.source[..at].matches('\n').count() + 1;
            self.problems.push(format!("line {line}: {what}"));
        }
    }

    /// What takes the place of an address, or of the whole tag.
    fn embed(&mut self, tag: &Tag, at: &Range<usize>, address: &str) -> Option<(Range<usize>, String)> {
        match &*tag.name {
            _ if is_its_own(address) => return None,
            _ if is_remote(address) => {}
            "iframe" | "embed" | "object" => {
                self.problem(at.start, &format!("<{}> cannot load {address}: a view is one page.", tag.name));
                return None;
            }
            "use" => {
                let what = "put the symbol in the page and name it by its #id.";
                self.problem(at.start, &format!("<use> cannot reach into {address}: {what}"));
                return None;
            }
            _ => {}
        }
        let (mime, bytes) = self.load(address, self.folder, at.start, ", or draw it in the page")?;
        let is_sheet = |(name, at): &(String, Range<usize>)| {
            name == "rel" && self.source[at.clone()].to_lowercase().contains("stylesheet")
        };
        let text = String::from_utf8_lossy(&bytes);
        if tag.name == "script" {
            let end = self.source[tag.body.end..].find('>').map_or(self.source.len(), |end| tag.body.end + end + 1);
            // Its own end must not be one for the page.
            return Some((tag.at.start..end, format!("<script>{}</script>", text.replace("</script", "<\\/script"))));
        }
        if tag.name == "link" && tag.attributes.iter().any(is_sheet) {
            let file = self.folder.join(plain(address));
            let style = self.style(&text, file.parent().unwrap_or(self.folder), at.start, false);
            return Some((tag.at.clone(), format!("<style>{}</style>", style.replace("</style", "<\\/style"))));
        }
        Some((at.clone(), data(mime, &bytes)))
    }

    /// A file named from a folder, or a problem said.
    fn load(&mut self, address: &str, folder: &Path, at: usize, or: &str) -> Option<(&'static str, Vec<u8>)> {
        let read = || {
            if is_remote(address) {
                return Err(format!(
                    "{address} is remote, and a view loads nothing remote. Embed the file from disk{or}."
                ));
            }
            let path = folder.join(plain(address));
            let mime = web(&path.to_string_lossy()).filter(|mime| !mime.starts_with("text/html"));
            let Some(mime) = mime else {
                return Err(format!(
                    "{address} is not a file a view can embed (images, fonts, audio, video, .css, .js)"
                ));
            };
            let shown = path.strip_prefix(self.cwd).unwrap_or(&path).to_string_lossy();
            let found =
                files::existing(self.cwd, &shown).map_err(|error| format!("{address}: {}", error.problem().message))?;
            // In base64, three bytes are four.
            if found.1.len() as usize / 3 * 4 > self.room {
                return Err(format!("{address} makes the page more than 4 MB. Use smaller images."));
            }
            fs::read(found.0.absolute).map(|bytes| (mime, bytes)).map_err(|error| format!("{address}: {error}"))
        };
        match read() {
            Ok((mime, bytes)) => {
                self.room = self.room.saturating_sub(bytes.len() / 3 * 4);
                Some((mime, bytes))
            }
            Err(what) => {
                self.problem(at, &what);
                None
            }
        }
    }

    /// A style with what its `url()` name. It is at a place of the page, or all of it is, for one that has a file.
    fn style(&mut self, css: &str, folder: &Path, at: usize, attribute: bool) -> String {
        let inline = self.source[at..].starts_with(css);
        let line = |found: usize| if inline { at + found } else { at };
        let plain = without_comments(css).to_ascii_lowercase();
        self.look(&plain, attribute);
        for (import, _) in plain.match_indices("@import") {
            self.problem(line(import), "@import is not followed: name the stylesheet with <link rel=\"stylesheet\">.");
        }
        let (mut whole, mut from) = (String::new(), 0);
        while let Some(open) = plain[from..].find("url(").map(|found| from + found + 4) {
            let start = open + css[open..].len() - css[open..].trim_start().len();
            let quote = css[start..].chars().next().filter(|letter| matches!(letter, '"' | '\''));
            let inner = start + usize::from(quote.is_some());
            let Some(length) = css[inner..].find(quote.unwrap_or(')')) else { break };
            let (address, end) = (css[inner..inner + length].trim(), inner + length + usize::from(quote.is_some()));
            whole += &css[from..start];
            match (!is_its_own(address)).then(|| self.load(address, folder, line(open), "")).flatten() {
                // Without quotes, which could end those of an attribute.
                Some((mime, bytes)) => whole += &data(mime, &bytes),
                None => whole += &css[start..end],
            }
            from = end;
        }
        whole + &css[from..]
    }

    /// Notes the colors and the fonts of a style that are not the app's.
    fn look(&mut self, css: &str, attribute: bool) {
        let declarations = css.split(['{', '}', ';']).filter_map(|rule| match rule.split_once(':') {
            Some((name, value)) => Some((name.trim(), value)),
            None => attribute.then_some(("", rule)),
        });
        for (name, value) in declarations {
            let value = value.trim();
            if name.starts_with("font") && value.contains(|letter: char| letter.is_alphabetic()) {
                let family = value.rsplit(' ').next().unwrap_or_default();
                if (name == "font-family" || value.contains(',')) && !value.contains("var(") && family != "inherit" {
                    self.fonts.push(value.into());
                }
            }
            for word in value.split([' ', ',']) {
                let hex = word.strip_prefix('#').is_some_and(|hex| {
                    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|letter| letter.is_ascii_hexdigit())
                });
                let function = ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|start| word.starts_with(start));
                if (hex || function) && !self.colors.iter().any(|color| color == word) {
                    self.colors.push(word.into());
                }
            }
        }
    }

    fn advice(&self, scheme: bool) -> Vec<String> {
        let mut advice = vec![];
        if !self.colors.is_empty() {
            let shown = self.colors.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            advice.push(format!(
                "{} fixed colors ({shown}) will not follow the user's theme or accent: use the variables \
                 (var(--color-foreground), var(--color-accent), var(--series-1)) or the classes of boite view help.",
                self.colors.len()
            ));
        }
        if let Some(font) = self.fonts.first() {
            advice.push(format!(
                "a font of its own ({font}) replaces the app's face: use var(--font-sans) or var(--font-mono), which \
                 the page already has."
            ));
        }
        if scheme {
            advice.push("Remove the page's color-scheme declaration. The view follows the app's theme.".into());
        }
        advice
    }
}

fn data(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", BASE64_STANDARD.encode(bytes))
}

/// The path of an address, without what a server would read.
fn plain(address: &str) -> String {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    percent_decode_str(path).decode_utf8_lossy().into_owned()
}

fn is_remote(address: &str) -> bool {
    let scheme = address.split("//").next().unwrap_or_default();
    address.contains("//") && (scheme.is_empty() || scheme.ends_with(':') && !scheme.contains('/'))
}

/// Whether nothing is loaded for an address: it is in the page already, or it is none.
fn is_its_own(address: &str) -> bool {
    let start = address.to_ascii_lowercase();
    address.is_empty()
        || ["data:", "blob:", "#", "javascript:", "about:", "mailto:"].iter().any(|own| start.starts_with(own))
}

/// The page as it is shown: the policy, the theme and the kit at the start of its head, on the line that opens it, so
/// that an error still names the line of the file.
pub fn document(page: &str) -> String {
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

    /// A folder with a page's files, and what a page in it becomes.
    fn built(source: &str) -> Built {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cwd = std::env::temp_dir().join(format!("boite-page-{}-{made}", std::process::id()));
        fs::create_dir_all(cwd.join("ui/css")).unwrap();
        for (path, text) in [
            ("secret.txt", "no"),
            ("ui/a b.png", "png"),
            ("ui/css/look.css", "b{background:url('../a b.png')}"),
            ("ui/run.js", "run('</script>')"),
        ] {
            fs::write(cwd.join(path), text).unwrap();
        }
        let built = build(source, &cwd.join("ui"), &cwd);
        fs::remove_dir_all(cwd).unwrap();
        built
    }

    #[test]
    fn what_a_page_names_goes_into_it() {
        const PNG: &str = "data:image/png;base64,cG5n";
        for (source, wanted) in [
            ("<img alt=\"a > b\" src='a%20b.png?v=2'>", format!("<img alt=\"a > b\" src='{PNG}'>")),
            ("<image xlink:href=\"/none\" href=#a>", String::new()),
            ("<p style=\"mask: URL( 'a b.png' )\">", format!("<p style=\"mask: URL( {PNG} )\">")),
            ("<link rel=stylesheet href=css/look.css>", format!("<style>b{{background:url({PNG})}}</style>")),
            ("<script defer src=run.js></script >x", "<script>run('<\\/script>')</script>x".into()),
            (
                "<!-- <img src=x.png> --><a href=\"https://x.y/a.png\">",
                "<!-- <img src=x.png> --><a href=\"https://x.y/a.png\">".into(),
            ),
            (
                "<script>'<img src=x.png>'</script><style>/* url(x.png) */</style>",
                "<script>'<img src=x.png>'</script><style>/* url(x.png) */</style>".into(),
            ),
        ] {
            let Built { html, problems, .. } = built(source);
            if wanted.is_empty() {
                assert_eq!(problems.len(), 1, "{source}: {problems:?}");
            } else {
                assert_eq!((html, problems), (wanted, vec![]), "{source}");
            }
        }
    }

    #[test]
    fn what_a_page_cannot_have_is_said_with_its_line() {
        for (source, wanted) in [
            (
                "\n<img src=//x.y/a.png>",
                "line 2: //x.y/a.png is remote, and a view loads nothing remote. Embed the file from disk, or draw it in the page.",
            ),
            (
                "<style>\n@import 'a.css';</style>",
                "line 2: @import is not followed: name the stylesheet with <link rel=\"stylesheet\">.",
            ),
            (
                "<style>a{b:url(https://x.y/z)}</style>",
                "line 1: https://x.y/z is remote, and a view loads nothing remote. Embed the file from disk.",
            ),
            ("<iframe src=a.html></iframe>", "line 1: <iframe> cannot load a.html: a view is one page."),
            (
                "<img src=../secret.txt>",
                "line 1: ../secret.txt is not a file a view can embed (images, fonts, audio, video, .css, .js)",
            ),
            ("<img src=../../a.png>", "line 1: ../../a.png: "),
            ("<img src=gone.png>", "line 1: gone.png: There is no "),
        ] {
            let problems = built(source).problems;
            assert!(problems.len() == 1 && problems[0].starts_with(wanted), "{source}: {problems:?}");
        }
    }

    #[test]
    fn a_page_is_told_what_is_not_the_look_of_the_app() {
        for (source, told) in [
            ("<style>#fed{color:var(--color-accent);font:600 13px/1.4 var(--font-sans)}</style>", vec![]),
            (
                "<style>p{color:#ff0000;border:1px solid rgb(0 0 0)}</style><path fill=\"#ff0000\"/>",
                vec!["2 fixed colors (#ff0000, rgb(0)"],
            ),
            ("<style>p{font-family:Arial,sans-serif}</style>", vec!["a font of its own (arial,sans-serif)"]),
            ("<style>:root{color-scheme:dark}</style>", vec!["Remove the page's color-scheme"]),
        ] {
            let advice = built(source).advice;
            assert_eq!(advice.len(), told.len(), "{source}: {advice:?}");
            assert!(advice.iter().zip(told).all(|(advice, told)| advice.starts_with(told)), "{source}: {advice:?}");
        }
    }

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
            let whole = document(page);
            assert!(whole.starts_with(before) && whole.ends_with(after), "{page}: {whole}");
            assert_eq!(whole.matches('\n').count(), page.matches('\n').count(), "the lines stay where they were");
        }
    }
}
