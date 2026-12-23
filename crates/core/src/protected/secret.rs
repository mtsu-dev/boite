//! What looks like a secret: by the name of its file, or by what it says. No answer ever repeats the name or the words.

use std::path::Path;

/// Why something is held back, in a word that says nothing of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Environment,
    PrivateKey,
    Credential,
    Secret,
}

/// Folders whose every file is one.
const FOLDERS: [&str; 7] = [".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker"];
const KEYS: [&str; 6] = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"];
const LOGINS: [&str; 7] = [".netrc", "_netrc", ".npmrc", ".pypirc", ".pgpass", ".htpasswd", ".git-credentials"];
const STORES: [&str; 4] = [".tfvars", ".tfstate", ".tfstate.backup", ".kdbx"];
/// What a line calls a secret, before `=` or `:`.
const NAMES: [&str; 13] = [
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "api-key",
    "accesskey",
    "access_key",
    "access-key",
    "privatekey",
    "private_key",
    "private-key",
];

/// What the path of a file says of it, whichever way its folders are parted.
pub fn path(path: &str) -> Option<Class> {
    let names: Vec<String> = path.split(['/', '\\']).map(str::to_ascii_lowercase).collect();
    if names.iter().any(|name| FOLDERS.contains(&&**name)) {
        return Some(Class::Credential);
    }
    names.iter().find_map(|name| of_name(name))
}

fn of_name(name: &str) -> Option<Class> {
    // `.env`, and `.env.local`: the name itself, or the name and an ending.
    let is = |known: &str| name.strip_prefix(known).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    let ends = |end: &&str| name.len() > end.len() && name.ends_with(end);
    if is(".env") || name == ".envrc" || name == ".dev.vars" {
        return Some(Class::Environment);
    }
    let of_ssh = name.strip_suffix(".pub").unwrap_or(name).strip_prefix("id_");
    if of_ssh.is_some_and(|kind| ["rsa", "dsa", "ecdsa", "ed25519"].contains(&kind))
        || KEYS.iter().any(|end| ends(&end))
    {
        return Some(Class::PrivateKey);
    }
    let is_named =
        ["credential", "credentials", "secret", "secrets"].iter().any(|known| is(known) || is(&format!(".{known}")));
    (is_named || LOGINS.contains(&name) || STORES.iter().any(|end| ends(&end))).then_some(Class::Credential)
}

/// What a text says of itself. A second look, for a secret that was copied into a file with a harmless name.
pub fn text(text: &[u8]) -> Option<Class> {
    if says_key(text) {
        return Some(Class::PrivateKey);
    }
    let gives =
        |(at, byte): (usize, &u8)| matches!(byte, b':' | b'=') && names_one(&text[..at]) && holds(&text[at + 1..]);
    text.iter().enumerate().any(gives).then_some(Class::Secret)
}

/// `-----BEGIN RSA PRIVATE KEY-----`, with any words between.
fn says_key(text: &[u8]) -> bool {
    const START: &[u8] = b"-----BEGIN ";
    const END: &[u8] = b"PRIVATE KEY-----";
    text.windows(START.len()).enumerate().filter(|(_, found)| found.eq_ignore_ascii_case(START)).any(|(at, _)| {
        let rest = &text[at + START.len()..];
        let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b' ';
        let words = rest.iter().take_while(|byte| is_word(byte)).count();
        // The end has words of its own, so it begins before they do.
        let start = (words + 5).checked_sub(END.len());
        start.is_some_and(|start| {
            rest.get(start..start + END.len()).is_some_and(|end| end.eq_ignore_ascii_case(END))
                && (start == 0 || rest[start - 1] == b' ')
        })
    })
}

/// Whether what stands before a sign names a secret, as in `{"api_key":` or `MY_TOKEN =`.
fn names_one(before: &[u8]) -> bool {
    let trimmed = before.trim_ascii_end();
    let trimmed = trimmed.strip_suffix(b"\"").or(trimmed.strip_suffix(b"'")).unwrap_or(trimmed);
    let is_part = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-');
    let start = trimmed.iter().rposition(|byte| !is_part(byte)).map_or(0, |at| at + 1);
    let (ahead, word) = trimmed.split_at(start);
    let word = word.to_ascii_lowercase();
    let is_name = NAMES.iter().any(|name| {
        word.strip_suffix(name.as_bytes())
            .is_some_and(|rest| rest.is_empty() || matches!(rest.last(), Some(b'_' | b'-')))
    });
    let ahead = ahead.strip_suffix(b"\"").or(ahead.strip_suffix(b"'")).unwrap_or(ahead);
    is_name && ahead.last().is_none_or(|byte| byte.is_ascii_whitespace() || matches!(byte, b'{' | b','))
}

fn holds(after: &[u8]) -> bool {
    after.iter().any(|byte| !byte.is_ascii_whitespace())
}

/// Whether a path is one of these, or in one.
pub fn is_in(path: &Path, folders: &[impl AsRef<Path>]) -> bool {
    folders.iter().any(|folder| path.starts_with(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_a_file_holds() {
        let known = [
            (".env", Class::Environment),
            ("app/.env.local", Class::Environment),
            (".envrc", Class::Environment),
            (".dev.vars", Class::Environment),
            ("deploy/id_ed25519", Class::PrivateKey),
            ("id_rsa.pub", Class::PrivateKey),
            ("certs/Site.PEM", Class::PrivateKey),
            (".git/config", Class::Credential),
            ("a\\.aws\\config", Class::Credential),
            ("credentials.json", Class::Credential),
            (".secret", Class::Credential),
            (".npmrc", Class::Credential),
            ("prod.tfvars", Class::Credential),
        ];
        for (name, class) in known {
            assert_eq!(path(name), Some(class), "{name}");
        }
        for name in ["src/environment.ts", "env", "secretary.md", "keys.ts", "id_rsa_guide.md", ".key", "git/config"] {
            assert_eq!(path(name), None, "{name}");
        }
    }

    #[test]
    fn a_text_gives_itself_away() {
        let secret = [
            "api_key=abc",
            "\"password\": \"x\"",
            "export MY-TOKEN: y",
            "{secret:1}",
            "a,token = z",
            "db.x_passwd=1",
            "line\n  private-key :\n value",
        ];
        for said in secret {
            assert_eq!(text(said.as_bytes()), Some(Class::Secret), "{said}");
        }
        let key = [
            "-----BEGIN PRIVATE KEY-----",
            "x -----begin RSA private key----- y",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        ];
        for said in key {
            assert_eq!(text(said.as_bytes()), Some(Class::PrivateKey), "{said}");
        }
        let harmless = [
            "tokens = 5",
            "mytoken=5",
            "token",
            "token=",
            "a.token=5",
            "(token=5)",
            "-----BEGIN PUBLIC KEY-----",
            "the secret is out",
        ];
        for said in harmless {
            assert_eq!(text(said.as_bytes()), None, "{said}");
        }
    }
}
