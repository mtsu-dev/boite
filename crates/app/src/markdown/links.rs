//! What a text leads to: an address, another conversation or a file, written as a link or bare among the words.

use crate::{
    app::{Order, Shown, With},
    texts::{COPY_LINK, COPY_PATH, OPEN, SHOW_IN_FOLDER, Text},
    theme::icon,
    words::Words,
};
use api::ThreadId;
use std::ops::Range;

const COPY_RELATIVE: Text = Text("Copy relative path", "Copier le chemin relatif");
const COPY_ADDRESS: Text = Text("Copy conversation address", "Copier l'adresse de la conversation");

/// A name alone is a file only with one of these at its end: `list.map` is code.
const ENDINGS: [&str; 78] = [
    "astro", "avif", "bash", "bat", "bmp", "c", "cc", "cfg", "cjs", "cmd", "conf", "cpp", "cs", "css", "csv", "cts",
    "cxx", "dart", "docx", "env", "ex", "fish", "gif", "go", "gradle", "h", "hpp", "htm", "html", "ini", "ipynb",
    "java", "jpeg", "jpg", "js", "json", "jsonc", "jsonl", "jsx", "kt", "less", "lock", "lua", "md", "mdx", "mjs",
    "mov", "mp3", "mp4", "mts", "ogg", "pdf", "php", "png", "pptx", "ps1", "py", "rb", "rs", "scss", "sh", "sql",
    "svelte", "svg", "swift", "toml", "ts", "tsv", "tsx", "txt", "vue", "wav", "webm", "webp", "xlsx", "xml", "yaml",
    "yml",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Something for the system: a page, a letter, a game.
    Outside(String),
    Thread(ThreadId),
    /// A path, with `/`, and the line in it.
    File(String, Option<u32>),
}

/// A line of the menu of a link.
pub type Way = (char, &'static str, Order);

impl Target {
    pub const fn is_file(&self) -> bool {
        matches!(self, Self::File(..))
    }

    pub fn order(&self) -> Order {
        match self {
            Self::Outside(address) => Order::Visit(address.clone()),
            Self::Thread(thread) => Order::Show(Shown::Thread(*thread)),
            Self::File(path, line) => Order::Linked(path.clone(), With::Opens(*line)),
        }
    }

    /// Where it leads, for who looks before pressing.
    pub fn address(&self) -> String {
        match self {
            Self::Outside(address) => address.clone(),
            Self::Thread(thread) => thread.to_string(),
            Self::File(path, None) => path.clone(),
            Self::File(path, Some(line)) => format!("{path}:{line}"),
        }
    }

    /// What its menu offers.
    pub fn ways(&self, words: &Words) -> Vec<Way> {
        let copy = |name, text: &str| (icon::COPY, words.say(name), Order::Copy(text.into()));
        let mut ways = vec![(icon::OUT, words.say(OPEN), self.order())];
        match self {
            Self::Outside(address) => ways.push(copy(COPY_LINK, address)),
            Self::Thread(thread) => ways.push(copy(COPY_ADDRESS, &thread.to_string())),
            Self::File(path, _) => ways.extend([
                (icon::FOLDER, words.say(SHOW_IN_FOLDER), Order::Linked(path.clone(), With::Shows)),
                (icon::COPY, words.say(COPY_PATH), Order::Linked(path.clone(), With::Copies)),
                (icon::COPY, words.say(COPY_RELATIVE), Order::Linked(path.clone(), With::CopiesWithin)),
            ]),
        }
        ways
    }
}

/// What the address of a link leads to, unless it is of a kind that no text may open.
pub fn target(raw: &str) -> Option<Target> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('#') || raw.contains(char::is_control) {
        return None;
    }
    if let Some(thread) = thread(raw) {
        return Some(Target::Thread(thread));
    }
    if serves(raw) {
        return Some(Target::Outside(format!("http://{raw}")));
    }
    let named = |scheme: &&str| {
        scheme.starts_with(|sign: char| sign.is_ascii_alphabetic())
            && scheme.chars().all(|sign| sign.is_ascii_alphanumeric() || "+.-".contains(sign))
    };
    let scheme = raw.split_once(':').map(|(scheme, _)| scheme).filter(named);
    let rest = scheme.map_or("", |scheme| &raw[scheme.len() + 1..]);
    let path = match scheme.map(str::to_ascii_lowercase).as_deref() {
        Some("http" | "https") => return web(rest).then(|| Target::Outside(raw.into())),
        Some("mailto") => return (!raw.contains(char::is_whitespace)).then(|| Target::Outside(raw.into())),
        Some("steam") => return game(rest).then(|| Target::Outside(raw.into())),
        Some("file") => {
            let path = rest.strip_prefix("//")?;
            // One of another machine is not read here.
            Some(path.strip_prefix("localhost").unwrap_or(path)).filter(|path| path.starts_with('/'))?
        }
        // The letter of a drive, or a name with a line.
        Some(drive) if drive.len() == 1 && rest.starts_with(['/', '\\']) => raw,
        Some(_) if rest.split(':').all(number) => raw,
        Some(_) => return None,
        None => raw,
    };
    let path = decoded(path)?.replace('\\', "/");
    if path.contains(char::is_control) || path.starts_with("//") {
        return None;
    }
    let drive = path.strip_prefix('/').filter(|path| path.as_bytes().get(1) == Some(&b':'));
    let (path, line) = lined(drive.unwrap_or(&path));
    (!path.is_empty()).then(|| Target::File(path.into(), line))
}

/// What a piece of code names, when it names something.
pub fn code(text: &str) -> Option<Target> {
    let bare = lined(text).0;
    let named = !text.contains(char::is_whitespace)
        && !bare.chars().all(|sign| sign.is_ascii_digit() || ".,/\\".contains(sign))
        && (starts(text) || text.starts_with("file://") || nested(text) || known(bare));
    (named || serves(text) || thread(text).is_some()).then(|| target(text)).flatten()
}

/// What is named bare among the words of a text, and where.
pub fn among(text: &str) -> Vec<(Range<usize>, Target)> {
    const AROUND: &str = "()[]{}<>\"'\u{ab}\u{bb}\u{201c}\u{201d}\u{2018}\u{2019},;`|";
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find(|sign: char| !sign.is_whitespace() && !AROUND.contains(sign)) {
        let from = at + start;
        let word = &text[from..];
        let address = ["https://", "http://", "steam://"].iter().any(|scheme| word.starts_with(scheme));
        let ends =
            |sign: char| sign.is_whitespace() || if address { "<>\"`".contains(sign) } else { AROUND.contains(sign) };
        let whole = &word[..word.find(ends).unwrap_or(word.len())];
        at = from + whole.len();
        let mut word = whole.trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '\'']);
        // The end of a bracket that began before it.
        while word.ends_with([')', ']']) && word.matches(['(', '[']).count() < word.matches([')', ']']).count() {
            word = word[..word.len() - 1].trim_end_matches(['.', ',']);
        }
        let named = address || thread(word).is_some() || starts(word) && word.len() > 3 && deep(word) || ended(word);
        found.extend(named.then(|| target(word)).flatten().map(|target| (from..from + word.len(), target)));
    }
    found
}

/// A conversation as the command line names it: `thr_x`, after the machine it is on or not.
fn thread(text: &str) -> Option<ThreadId> {
    let id = text.rsplit('/').next()?;
    let place = text.strip_suffix(id)?.trim_end_matches('/');
    let plain = |sign: char| sign.is_ascii_alphanumeric() || "_.-".contains(sign);
    (id.starts_with("thr_") && place.chars().all(plain)).then(|| id.parse().ok()).flatten()
}

/// A server of this network, by its address and its port: a port is no line.
fn serves(text: &str) -> bool {
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((host, port)) = host.rsplit_once(':') else { return false };
    let bracketed = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));
    let local = host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || bracketed.is_some_and(|host| host.parse::<std::net::Ipv6Addr>().is_ok());
    local && port.parse::<u16>().is_ok() && !text.contains(char::is_whitespace)
}

fn web(rest: &str) -> bool {
    rest.strip_prefix("//").is_some_and(|host| host.starts_with(|sign: char| sign.is_alphanumeric() || sign == '['))
        && !rest.contains(char::is_whitespace)
}

/// A game by its number, and nothing it would be started with.
fn game(rest: &str) -> bool {
    let mut parts = rest.trim_start_matches('/').trim_end_matches('/').split('/');
    let does = parts.next().is_some_and(|does| ["run", "rungameid", "store", "install"].contains(&does));
    rest.starts_with("//") && does && parts.next().is_some_and(number) && parts.next().is_none()
}

fn number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|sign| sign.is_ascii_digit())
}

/// Whether it begins as only a path does.
fn starts(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && b"/\\".contains(&bytes[2]);
    drive || text.trim_start_matches('.').starts_with(['/', '\\']) && !text.starts_with("...")
}

/// More than one step from the root: `/help` is a command, and `\frac` a word of a formula.
fn deep(text: &str) -> bool {
    !text.starts_with(['/', '\\']) || text[1..].contains('/') && !text.starts_with("//")
}

fn plain(part: &str) -> bool {
    !part.is_empty() && part.chars().all(|sign| sign.is_alphanumeric() || "_@.-+".contains(sign))
}

/// Whether it is a path of folders, with no sign that a path does not have.
fn nested(text: &str) -> bool {
    let first = text.split(['/', '\\']).next().unwrap_or_default();
    first.len() < text.len() && plain(first)
}

/// A path among words is one only when it ends as a file does.
fn ended(text: &str) -> bool {
    let path = lined(text).0;
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let letters = ending.contains(|sign: char| sign.is_ascii_alphabetic());
    let short = (1..=8).contains(&ending.len()) && letters && ending.chars().all(|sign| sign.is_ascii_alphanumeric());
    nested(path) && short && path.split(['/', '\\']).all(plain)
}

fn known(name: &str) -> bool {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase());
    plain(name) && ending.is_some_and(|ending| ENDINGS.contains(&&*ending))
}

/// A path and its line, written `:12`, `:12:4` or `#L12`.
pub fn lined(path: &str) -> (&str, Option<u32>) {
    if let Some((before, line)) = path.rsplit_once("#L") {
        let digits = line.find(|sign: char| !sign.is_ascii_digit()).unwrap_or(line.len());
        if let Ok(line) = line[..digits].parse() {
            return (before, Some(line));
        }
    }
    let tail = |path: &'_ str| path.rsplit_once(':').and_then(|(_, line)| line.parse::<u32>().ok());
    let Some(last) = tail(path) else { return (path, None) };
    let before = path.rsplit_once(':').map_or(path, |(before, _)| before);
    match tail(before) {
        Some(line) => (before.rsplit_once(':').map_or(before, |(path, _)| path), Some(line)),
        None => (before, Some(last)),
    }
}

/// The same with each `%20` as the letter it stands for, or nothing when that is no text.
fn decoded(text: &str) -> Option<String> {
    let (mut bytes, mut signs) = (Vec::new(), text.bytes());
    while let Some(sign) = signs.next() {
        let digit = |sign: Option<u8>| char::from(sign?).to_digit(16);
        bytes.push(match sign {
            b'%' => (digit(signs.next())? * 16 + digit(signs.next())?) as u8,
            sign => sign,
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: Option<u32>) -> Option<Target> {
        Some(Target::File(path.into(), line))
    }

    #[test]
    fn an_address_leads_where_it_says() {
        let outside = |address: &str| Some(Target::Outside(address.into()));
        assert_eq!(target("https://a.test/b"), outside("https://a.test/b"));
        assert_eq!(target("localhost:3000/admin"), outside("http://localhost:3000/admin"));
        assert_eq!(target("192.168.1.7:80"), outside("http://192.168.1.7:80"));
        assert_eq!(target("mailto:a@b.test"), outside("mailto:a@b.test"));
        assert_eq!(target("steam://run/440"), outside("steam://run/440"));
        assert_eq!(target("src/a%20b.ts:12:4"), file("src/a b.ts", Some(12)));
        assert_eq!(target("a.rs#L7-L9"), file("a.rs", Some(7)));
        assert_eq!(target("a.rs:7"), file("a.rs", Some(7)));
        assert_eq!(target("/C:/Dev/a.rs"), file("C:/Dev/a.rs", None));
        assert_eq!(target("file:///C:\\Dev\\a.rs"), file("C:/Dev/a.rs", None));
        for refused in
            ["steam://run/440//-x", "javascript:alert(1)", "//host/share", "file://host/a", "#top", "a\nb", "%ff", ""]
        {
            assert_eq!(target(refused), None, "{refused:?}");
        }
        let id = ThreadId::new();
        assert_eq!(target(&format!("box/{id}")), Some(Target::Thread(id)));
    }

    #[test]
    fn code_is_a_link_only_when_it_names_a_file() {
        for named in ["src/app.ts", "./run", "Cargo.toml", "main.rs:12", "C:\\Dev\\a", "src/lib"] {
            assert!(matches!(code(named), Some(Target::File(..))), "{named}");
        }
        for not in ["list.map", "1/2", "3.14", "a b/c.rs", "x", "a()", "::std"] {
            assert_eq!(code(not), None, "{not}");
        }
    }

    #[test]
    fn what_a_text_names_is_found_among_its_words() {
        let found = |text: &str| among(text).into_iter().map(|(range, _)| text[range].to_string()).collect::<Vec<_>>();
        assert_eq!(found("See (src/app.ts:4), then https://a.test/b_(c)."), ["src/app.ts:4", "https://a.test/b_(c)"]);
        assert_eq!(found("In /etc/hosts or C:\\dev\\a.exe, not /help."), ["/etc/hosts", "C:\\dev\\a.exe"]);
        assert_eq!(found("and/or 24/7 1.5/2.5 e.g. a.b \u{e9}t\u{e9}/\u{ea}tre"), Vec::<String>::new());
        assert_eq!(found("(https://a.test)"), ["https://a.test"]);
        assert_eq!(found("So \\(\\frac{a}{b}\\) and \\sqrt{2}"), Vec::<String>::new());
    }
}
