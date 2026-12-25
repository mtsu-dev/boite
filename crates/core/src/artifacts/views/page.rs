//! A page an agent wrote, made whole. What it names on the disk goes into it, what it cannot have is a problem to fix,
//! and the look of the app comes with it, under a policy that lets nothing in or out.

use super::super::web;
use crate::{
    files,
    markup::{Tag, tags, without_comments},
    words,
};
use percent_encoding::percent_decode_str;
use std::{fs, ops::Range, path::Path};

/// What a page may weigh with everything in it.
pub const HEAVIEST: usize = 4 << 20;

/// How many problems are told at once.
const TOLD: usize = 12;
/// The tags that load something as the page opens, the attributes that say what, and those whose value is a style.
const LOADING: [&str; 13] = [
    "img", "image", "source", "video", "audio", "track", "script", "link", "use", "input", "iframe", "embed", "object",
];
const ADDRESSES: [&str; 5] = ["src", "href", "xlink:href", "poster", "data"];
const STYLES: [&str; 10] =
    ["style", "fill", "stroke", "mask", "clip-path", "filter", "marker-start", "marker-mid", "marker-end", "cursor"];
/// The other attributes of a drawing that have a color or a font.
const LOOKS: [&str; 4] = ["color", "stop-color", "flood-color", "font-family"];
/// What has a color, a drawing's own attribute among it, and the names of the common ones.
const COLORED: [&str; 9] =
    ["", "fill", "stroke", "color", "stop-color", "background", "background-color", "border", "border-color"];
const NAMES: [&str; 21] = [
    "black", "white", "red", "green", "blue", "yellow", "orange", "purple", "pink", "gray", "grey", "brown", "cyan",
    "magenta", "navy", "teal", "lime", "gold", "silver", "maroon", "olive",
];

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
    let (problems, colors, fonts) = (vec![], vec![], vec![]);
    let mut page = Page { source, folder, cwd, room: HEAVIEST, problems, colors, fonts, scheme: false };
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    for tag in tags(source) {
        for (name, at) in &tag.attributes {
            let value = &source[at.clone()];
            if STYLES.contains(&&**name) {
                edits.push((at.clone(), page.style(value, folder, at.start, true)));
            } else if ADDRESSES.contains(&&**name) && LOADING.contains(&&*tag.name) {
                edits.extend(page.embed(&tag, at, value.trim()));
            } else if LOOKS.contains(&&**name) {
                page.look(&format!("{name}:{value}"), false);
            }
            page.scheme |= tag.name == "meta" && name == "name" && value.eq_ignore_ascii_case("color-scheme");
        }
        if tag.name == "style" {
            let style = &source[tag.body.clone()];
            edits.push((tag.body.clone(), page.style(style, folder, tag.body.start, false)));
        } else if tag.name == "script" {
            page.look_in_script(&source[tag.body.clone()]);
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
    let advice = page.advice();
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
    /// It says itself whether it is light or dark.
    scheme: bool,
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
            return Some((tag.at.start..end, within("script", &text)));
        }
        if tag.name == "link" && tag.attributes.iter().any(is_sheet) {
            let file = self.folder.join(plain(address));
            let style = self.style(&text, file.parent().unwrap_or(self.folder), at.start, false);
            return Some((tag.at.clone(), within("style", &style)));
        }
        Some((at.clone(), words::data_url(mime, &bytes)))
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
            let found = files::existing(self.cwd, &*shown)
                .map_err(|error| format!("{address}: {}", error.problem().message))?;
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
        let plain = without_comments(css);
        self.look(&plain, attribute);
        let plain = plain.to_ascii_lowercase();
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
                Some((mime, bytes)) => whole += &words::data_url(mime, &bytes),
                None => whole += &css[start..end],
            }
            from = end;
        }
        whole + &css[from..]
    }

    /// Notes the colors and the fonts of a style that are not the app's.
    fn look(&mut self, css: &str, attribute: bool) {
        let declarations = css.split(['{', '}', ';']).filter_map(|rule| match rule.split_once(':') {
            Some((name, value)) => Some((name.trim().to_ascii_lowercase(), value)),
            None => attribute.then_some((String::new(), rule)),
        });
        for (name, value) in declarations {
            let value = value.trim();
            if name.starts_with("font") && value.contains(|letter: char| letter.is_alphabetic()) {
                let family = value.rsplit(' ').next().unwrap_or_default();
                if (name == "font-family" || value.contains(',')) && !value.contains("var(") && family != "inherit" {
                    self.fonts.push(value.into());
                }
            }
            self.scheme |= name == "color-scheme";
            self.look_for_colors(&name, value);
        }
    }

    /// Notes the colors that a script draws with, on a canvas or in what it writes. A word like `red` may mean anything
    /// there.
    fn look_in_script(&mut self, script: &str) {
        let ends = ['"', '\'', '`', ':', ';', '{', '}'];
        without_comments(script).split(ends).for_each(|text| self.look_for_colors("script", text));
    }

    /// Notes the colors among the words of what `name` is set to.
    fn look_for_colors(&mut self, name: &str, value: &str) {
        for word in values(value) {
            let hex = word.strip_prefix('#').is_some_and(|hex| {
                matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|letter| letter.is_ascii_hexdigit())
            });
            let function = ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|start| {
                word.strip_prefix(start).is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))
            });
            let named = COLORED.contains(&name) && NAMES.contains(&&*word);
            if (hex || function || named) && !self.colors.contains(&word) {
                self.colors.push(word);
            }
        }
    }

    fn advice(&self) -> Vec<String> {
        let mut advice = vec![];
        if !self.colors.is_empty() {
            let shown = self.colors.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            let (number, more) = (self.colors.len(), if self.colors.len() > 4 { ", and more" } else { "" });
            let plural = if number == 1 { "" } else { "s" };
            advice.push(format!(
                "{number} fixed color{plural} ({shown}{more}) will not follow the user's theme or accent: use the \
                 variables (var(--color-foreground), var(--color-accent), var(--series-1)) or the classes of boite \
                 view help."
            ));
        }
        if let Some(font) = self.fonts.first() {
            advice.push(format!(
                "a font of its own ({font}) replaces the app's face: use var(--font-sans) or var(--font-mono), which \
                 the page already has."
            ));
        }
        if self.scheme {
            advice.push("Remove the page's color-scheme declaration. The view follows the app's theme.".into());
        }
        advice
    }
}

/// The words of a value in small letters, with each function whole and without its spaces.
fn values(value: &str) -> Vec<String> {
    let (mut words, mut depth) = (vec![String::new()], 0_usize);
    for letter in value.chars().map(|letter| letter.to_ascii_lowercase()) {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 && (letter == ',' || letter.is_whitespace()) {
            words.push(String::new());
        } else if !letter.is_whitespace() {
            words.last_mut().expect("there is one").push(letter);
        }
    }
    words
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

/// The text of a file as an element of the page. An end of that element in it, in any case, is none for the page.
fn within(name: &str, text: &str) -> String {
    let (mut element, mut from) = (format!("<{name}>"), 0);
    for (at, _) in text.to_ascii_lowercase().match_indices(&format!("</{name}")) {
        element += &text[from..at];
        element += "<\\";
        from = at + 1;
    }
    element + &text[from..] + "</" + name + ">"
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
            ("ui/css/dark.css", "html{color-scheme:dark}"),
            ("ui/run.js", "run('é</script></SCRIPT>')"),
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
            ("<script defer src=run.js></script >x", "<script>run('é<\\/script><\\/SCRIPT>')</script>x".into()),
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
            ("<img src=gone.png>", "line 1: gone.png: path does not exist: "),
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
                "<style>p{COLOR:#FF0000;border:1px solid rgb(0, 0, 0)}</style><path fill=\"red\"/><p title=\"red\">",
                vec!["3 fixed colors (#ff0000, rgb(0,0,0), red) will"],
            ),
            ("<p style=\"color: teal; animation: red 1s\">", vec!["1 fixed color (teal) will"]),
            (
                "<style>a{color:#111}b{color:#222}c{color:#333}d{color:#444}e{color:rgb(var(--x) 1)}f{color:#555}</style>",
                vec!["5 fixed colors (#111, #222, #333, #444, and more) will"],
            ),
            ("<style>p{font-family:Arial, sans-serif}</style>", vec!["a font of its own (Arial, sans-serif)"]),
            ("<style>:root{color-scheme:dark}</style>", vec!["Remove the page's color-scheme"]),
            ("<style>:root{Color-Scheme : dark}</style>", vec!["Remove the page's color-scheme"]),
            ("<html style='color-scheme: dark'>", vec!["Remove the page's color-scheme"]),
            ("<link rel=stylesheet href=css/dark.css>", vec!["Remove the page's color-scheme"]),
            ("<style>/* color-scheme: */ @media (prefers-color-scheme:dark){p{margin:0}}</style>", vec![]),
            ("<text font-family=\"Arial, sans-serif\"/>", vec!["a font of its own (Arial, sans-serif)"]),
            ("<stop stop-color=\"#F00\"/><stop stop-color=blue>", vec!["2 fixed colors (#f00, blue) will"]),
            (
                "<script>/* #fff */ pen.fillStyle = '#0f0'; draw({color:\"rgb(1, 2, 3)\"}, 'red', x.#add)</script>",
                vec!["2 fixed colors (#0f0, rgb(1,2,3)) will"],
            ),
        ] {
            let advice = built(source).advice;
            assert_eq!(advice.len(), told.len(), "{source}: {advice:?}");
            assert!(advice.iter().zip(told).all(|(advice, told)| advice.starts_with(told)), "{source}: {advice:?}");
        }
    }
}
