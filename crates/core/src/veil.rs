//! What is taken out of a text of the log.
//!
//! [`clean`] takes out what looks like a secret before a line is kept. The [`Veil`] takes out what is personal before
//! one leaves its owner: names, paths and addresses become placeholders, the same ones each time on this machine, so
//! that a story can still be followed.

use crate::{App, error::Result, logs::story::PRINTED, order, server, store::View, token};
use api::{
    accounts::Account,
    logs::{Origin, Record},
    projects::Project,
};
use serde_json::Value;
use std::{collections::HashMap, env, net::IpAddr};

/// What the secrets of the services an agent works with begin with, and those of this core.
const SECRETS: [&str; 11] =
    ["sk-", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "eyJ"];
/// What is said to be one where it is written.
const SAID: [&str; 9] =
    ["token", "secret", "password", "apikey", "api_key", "api-key", "authorization", "grant", "cookie"];
const REDACTED: &str = "[redacted]";
/// What stands for the words of an agent, which can repeat those of a person.
const KEPT: &str = "[agent output kept on this machine]";
/// Names that say which service was away, and nothing of the person.
const PUBLIC: &str = "\
    anthropic.com claude.ai claude.com openai.com chatgpt.com x.ai grok.com googleapis.com google.com \
    gstatic.com github.com githubusercontent.com githubassets.com npmjs.org npmjs.com bun.sh nodejs.org \
    posthog.com cloudflare.com microsoft.com microsoftonline.com windows.net windowsupdate.com apple.com \
    mozilla.org opencode.ai deepseek.com mistral.ai openrouter.ai models.dev tauri.app rust-lang.org crates.io \
    pypi.org python.org sentry.io tailscale.com astral.sh docker.com docker.io";
/// Names a project or a person can have that are words of Boite too, those of the placeholders among them.
const COMMON: &str = "\
    boite brain app apps web test tests core server client shell main demo docs home user users root admin dev \
    src data code work project projects default public local localhost claude codex agent agents thread threads \
    turn turns window windows linux host email owner repo private path ip6 mac none redacted";

/// Changes the words of a text and keeps all that is between them.
fn words(text: &str, mut change: impl FnMut(&str) -> Option<String>) -> String {
    let is_between = |letter: char| letter.is_whitespace() || "\"'`<>()[]{},;|".contains(letter);
    let mut changed = String::with_capacity(text.len());
    for piece in text.split_inclusive(is_between) {
        let word = piece.trim_end_matches(is_between);
        match change(word).filter(|_| !word.is_empty()) {
            Some(other) => changed.push_str(&other),
            None => changed.push_str(word),
        }
        changed.push_str(&piece[word.len()..]);
    }
    changed
}

/// A line of the log without its secrets, of `most` letters at most. An error can quote what it failed on.
pub fn clean(text: &str, most: usize) -> String {
    let without = secretless(&quoted(text), false);
    without.chars().filter(|letter| !letter.is_control() || letter.is_whitespace()).take(most).collect()
}

/// What somebody wrote for others to read, without its secrets. The rest stays, down to the question of an address.
pub fn mask(text: &str) -> String {
    secretless(text, true).replace(REDACTED, "[secret]")
}

/// A private key goes whole: its lines do not say what they are.
fn keyless(text: &str) -> String {
    let (mut kept, mut rest) = (String::new(), text);
    while let Some((before, key)) = rest.split_once("-----BEGIN ") {
        kept.push_str(before);
        match key.split_once("-----") {
            Some((name, lines)) if name.ends_with("PRIVATE KEY") => {
                kept.push_str(REDACTED);
                let after = lines.split_once("-----END ").and_then(|(_, end)| end.split_once("-----"));
                rest = after.map_or("", |(_, after)| after);
            }
            _ => {
                kept.push_str("-----BEGIN ");
                rest = key;
            }
        }
    }
    kept + rest
}

fn secretless(text: &str, whole: bool) -> String {
    let is_said = |name: &str| {
        let end = |said: &str| name.as_bytes().rchunks(said.len()).next();
        SAID.iter().any(|said| end(said).is_some_and(|end| end.eq_ignore_ascii_case(said.as_bytes())))
    };
    // The next word is one: after `Bearer`, or after the name of a secret and its colon.
    let (mut named, mut next) = (false, false);
    words(&keyless(text), |word| {
        if word.is_empty() {
            return None;
        }
        if named && matches!(word, ":" | "=") {
            (named, next) = (false, true);
            return None;
        }
        if std::mem::take(&mut next) && !matches!(word, "Bearer" | "Basic") {
            return Some(REDACTED.into());
        }
        named = is_said(word);
        next = matches!(word, "Bearer" | "Basic") || word.strip_suffix([':', '=']).is_some_and(is_said);
        if let Some((name, _)) = word.split_once(['=', ':']).filter(|(name, value)| is_said(name) && !value.is_empty())
        {
            return Some(format!("{name}={REDACTED}"));
        }
        if word.len() > 11 && SECRETS.iter().any(|secret| word.starts_with(secret)) {
            return Some(REDACTED.into());
        }
        // Anything can be in the question of an address, and a password before its host.
        let (scheme, rest) = word.split_once("://")?;
        let rest = rest.split(['?', '#']).next()?;
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let host = host.rsplit('@').next()?;
        let question = &word[scheme.len() + 3 + rest.len()..];
        let tells =
            question.split(['?', '&', '#']).filter_map(|one| one.split_once('=')).any(|(name, _)| is_said(name));
        Some(format!("{scheme}://{host}{path}{}", if whole && !tells { question } else { "" }))
    })
}

/// Whoever reads JSON quotes the text that was not what it expected: `invalid type: string "..."`.
fn quoted(text: &str) -> String {
    let mut pieces = text.split("string \"");
    let mut kept = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        let end =
            piece.match_indices('"').find(|(at, _)| !piece[..*at].ends_with('\\')).map_or(piece.len(), |(at, _)| at);
        kept.push_str("string \"...");
        kept.push_str(&piece[end..]);
    }
    kept
}

/// The names and the paths of this machine, and what each is called outside of it.
pub struct Veil {
    /// By the first letter, the longest first: a project is more than the home it is in.
    names: HashMap<char, Vec<(String, String)>>,
    salt: String,
}

impl Veil {
    pub fn new(app: &App, view: &View) -> Result<Self> {
        // Nobody can try names against the placeholders without the key of this core.
        let mut veil = Self { names: HashMap::new(), salt: app.keys.sign("the names in the log") };
        for Project { name, path, .. } in view.rows("", [])? {
            let project = veil.called("project", &path);
            veil.add(&path, project.clone());
            veil.word(&name, project);
        }
        for Account { label, identity, provider_id, .. } in view.rows("", [])? {
            for name in [Some(label), identity].into_iter().flatten().filter(|name| *name != provider_id) {
                veil.word(&name, veil.called("private", &name));
            }
        }
        veil.add(&app.dir.to_string_lossy(), "<data>".into());
        if let Some(home) = env::home_dir() {
            veil.add(&home.to_string_lossy(), "~".into());
        }
        // A worktree or a folder beside the projects says as much of the person as theirs do.
        let latest = "SELECT data ->> 'cwd' FROM threads INDEXED BY threads_folder
                      GROUP BY 1 ORDER BY max(updated) DESC LIMIT 1000";
        let mut folders = view.all(latest, [], |row| row.get::<_, String>(0))?;
        folders.retain(|folder| {
            let known = folder.chars().next().and_then(|first| veil.known(first, folder));
            known.is_none_or(|(_, called)| called == "~")
        });
        for folder in folders {
            veil.add(&folder, veil.called("project", &folder));
        }
        for user in ["USER", "USERNAME"].into_iter().filter_map(|name| env::var(name).ok()) {
            veil.word(&user, "<user>".into());
        }
        for name in [server::hostname(), server::machine_name()] {
            veil.word(&name, "<host>".into());
        }
        veil.names.values_mut().for_each(|names| order::by_key(names, |(name, _)| std::cmp::Reverse(name.len())));
        Ok(veil)
    }

    /// The same name gets the same placeholder in every text of this machine.
    fn called(&self, kind: &str, name: &str) -> String {
        format!("<{kind}:{}>", &token::hash(format!("{}{}", self.salt, name.to_lowercase()))[..8])
    }

    /// What a project is called.
    pub fn project(&self, path: Option<&str>) -> String {
        path.map_or_else(|| "<none>".into(), |path| self.called("project", path))
    }

    fn add(&mut self, name: &str, called: String) {
        let name = name.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/");
        if let Some(first) = name.chars().next() {
            self.names.entry(first).or_default().push((name, called));
        }
    }

    /// A name in a sentence: a short one or a common one would take words that are not about it.
    fn word(&mut self, name: &str, called: String) {
        if name.chars().count() > 2 && !COMMON.split(' ').any(|common| common == name.to_lowercase()) {
            self.add(name, called);
        }
    }

    pub fn text(&self, text: &str) -> String {
        // Before the names, which would leave the rest of an address.
        let text = words(text, |word| {
            let (who, at) = word.split_once('@')?;
            (!who.is_empty() && at.contains('.') && !word.contains('/')).then(|| "<email>".into())
        });
        let mut named = String::with_capacity(text.len());
        let mut rest = &*text;
        let mut in_word = false;
        while let Some(letter) = rest.chars().next() {
            let known = if in_word { None } else { self.known(letter, rest) };
            if let Some((length, called)) = known {
                named.push_str(called);
                rest = &rest[length..];
                in_word = false;
                continue;
            }
            named.push(letter);
            rest = &rest[letter.len_utf8()..];
            in_word = letter.is_alphanumeric() || letter == '_';
        }
        words(&named, |word| self.address(word))
    }

    /// The name a text begins with.
    fn known(&self, first: char, text: &str) -> Option<(usize, &str)> {
        let names = self.names.get(&first.to_lowercase().next()?)?;
        names.iter().find_map(|(name, called)| {
            let mut left = text.char_indices().peekable();
            for wanted in name.chars() {
                let (_, letter) = left.next()?;
                if letter == '\\' && wanted == '/' {
                    // JSON has two of them.
                    left.next_if(|(_, letter)| *letter == '\\');
                } else if letter.to_lowercase().next() != Some(wanted) {
                    return None;
                }
            }
            let (end, after) = left.next().unwrap_or((text.len(), ' '));
            (!after.is_alphanumeric() && after != '_').then_some((end, &**called))
        })
    }

    /// What a word that names a machine or a person is called.
    fn address(&self, word: &str) -> Option<String> {
        if let Some((scheme, rest)) = word.split_once("://") {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let name = host.split(':').next()?;
            let is_public = PUBLIC.split(' ').any(|public| {
                name.strip_suffix(public).is_some_and(|before| before.is_empty() || before.ends_with('.'))
            });
            return match name {
                "" | "127.0.0.1" | "localhost" => None,
                // The path says whose repository it is.
                _ if is_public && (!name.contains("github") || path.len() < 2) => None,
                _ if is_public => Some(format!("{scheme}://{name}/{}", self.called("path", path))),
                _ => Some(format!("{scheme}://{}", self.called("host", name))),
            };
        }
        let bare = word.trim_end_matches(['.', ':']);
        let (host, port) = bare.rsplit_once(':').filter(|(host, _)| host.contains('.')).unwrap_or((bare, ""));
        if let Ok(ip) = host.parse::<IpAddr>().map(|ip| !ip.is_loopback() && !ip.is_unspecified()) {
            return ip.then(|| if port.is_empty() { "<ip>".into() } else { format!("<ip>:{port}") });
        }
        let is_card = |sign| {
            bare.len() == 17 && bare.split(sign).all(|two| two.len() == 2 && u8::from_str_radix(two, 16).is_ok())
        };
        if is_card(':') || is_card('-') {
            return Some("<mac>".into());
        }
        // The home of somebody else.
        ["/home/", "/Users/", "\\Users\\"].iter().find_map(|homes| {
            let (before, after) = word.split_once(homes)?;
            let rest = after.find(['/', '\\']).map_or("", |end| &after[end..]);
            (!after.is_empty()).then(|| format!("{before}{homes}<user>{rest}"))
        })
    }

    pub fn record(&self, mut record: Record) -> Record {
        let Record { origin, line, model, .. } = &mut record;
        *model = model.take().map(|model| words(&model, |word| self.address(word)));
        // Those of the core are words of its code, those of a client are its own.
        if *origin == Origin::Ui {
            (line.source, line.event) = (self.text(&line.source), self.text(&line.event));
        }
        line.message = if line.event == PRINTED { KEPT.into() } else { self.text(&line.message) };
        for (name, value) in line.data.iter_mut().flatten() {
            if let Value::String(text) = value {
                *text = if name == "stderrTail" { KEPT.into() } else { self.text(text) };
            }
        }
        record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_secret_is_kept() {
        for (said, kept) in [
            ("the port 80 is taken: Address in use (os error 98)", None),
            ("thr_k3v9x2m7q4w8b1n6c5z0: turn/session.rs:112", None),
            ("Authorization: Bearer abc.def-ghi, then", Some("Authorization: Bearer [redacted], then")),
            ("authorization: Basic dXNlcjpwYXNz", Some("authorization: Basic [redacted]")),
            (r#"{"token": "abc", "port": 1}"#, Some(r#"{"token": "[redacted]", "port": 1}"#)),
            ("GITHUB_TOKEN=abc npm run", Some("GITHUB_TOKEN=[redacted] npm run")),
            ("with sk-ant-REDACTED", Some("with [redacted]")),
            ("https://me:pass@a.dev/x?key=1#2 is away", Some("https://a.dev/x is away")),
            (
                r#"invalid type: string "my \"own\" words", expected u64"#,
                Some(r#"invalid type: string "...", expected u64"#),
            ),
        ] {
            assert_eq!(clean(said, 4096), kept.unwrap_or(said));
        }
        assert_eq!(clean("a\0b é é", 4), "ab é");
        let key = "with\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\nabcd\n-----END RSA PRIVATE KEY-----\nin it";
        assert_eq!(clean(key, 4096), "with\n[redacted]\nin it");
        for (said, kept) in [
            (r#"it says "string "a b"" at https://a.dev/x?id=3#top"#, None),
            ("https://me:pass@a.dev/x?token=abc", Some("https://a.dev/x")),
            ("password: hunter2, then", Some("password: [secret], then")),
            ("-----BEGIN CERTIFICATE----- stays", None),
        ] {
            assert_eq!(mask(said), kept.unwrap_or(said));
        }
    }

    #[test]
    fn nothing_personal_goes_out() {
        let mut veil = Veil { names: HashMap::new(), salt: "salt".into() };
        for (name, called) in [
            ("/home/ana/work/Secret Game", "<project:1>"),
            ("Secret Game", "<project:1>"),
            (r"C:\Users\Ana\code", "<project:2>"),
            ("/home/ana", "~"),
            ("ana", "<user>"),
        ] {
            veil.word(name, called.into());
        }
        veil.word("app", "<project:3>".into());
        for (said, told) in [
            ("in /home/ana/work/secret game/src/a.rs:3", "in <project:1>/src/a.rs:3"),
            ("'Secret Game' and banana app", "'<project:1>' and banana app"),
            (r#"{"cwd":"c:\\users\\ana\\code\\x"}"#, r#"{"cwd":"<project:2>\\x"}"#),
            ("/home/ana/.claude, /home/bob/x of Ana.", "~/.claude, /home/<user>/x of <user>."),
            ("ana@boite.app from 192.168.1.7:80 or 127.0.0.1:80", "<email> from <ip>:80 or 127.0.0.1:80"),
            ("bob@boite.app, fe80::1, 14:03:22, aa:bb:cc:dd:ee:ff", "<email>, <ip>, 14:03:22, <mac>"),
            ("https://api.anthropic.com/v1/messages answers 529", "https://api.anthropic.com/v1/messages answers 529"),
        ] {
            assert_eq!(veil.text(said), told);
        }
        for (address, kept) in [("https://git.lan/a/b", "git.lan"), ("https://github.com/bob/game", "bob")] {
            assert!(!veil.text(address).contains(kept), "{address}");
        }
    }
}
