//! What a panel app may show: a file of its project, JSON that anybody can read, or how its conversation is doing.
//!
//! The owner allows one by reading its name, so the name is all there is to it: no link leads elsewhere, no address
//! carries a secret or stays on this network, and what looks like a secret never reaches the page. When something is
//! wrong with one it is only unavailable, for the reason would tell of what the page may not see.

use crate::{
    App,
    error::{Error, Result, refuse},
    policy, projects, veil, web,
};
use api::{
    ThreadId,
    panel_apps::{SourceSpec, Work},
    policy::Rule,
    projects::Project,
    threads::Thread,
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE},
};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

const LARGEST: usize = 128 << 10;
const LONGEST: usize = 2048;
const LIMIT: Duration = Duration::from_secs(10);

/// The same source in the only way it is written, or why it cannot be one.
pub fn check(spec: SourceSpec) -> Result<SourceSpec> {
    match spec {
        SourceSpec::File { path } if !is_plain(&path) => {
            refuse!("spec.path: expected a relative, non-sensitive project file path")
        }
        SourceSpec::Https { url } => match address(&url) {
            Some(url) => Ok(SourceSpec::Https { url }),
            None => refuse!("spec.url: expected a public HTTPS URL without credentials, query or fragment"),
        },
        spec => Ok(spec),
    }
}

/// Whether a path is read the same way by every system, and names nothing that is usually secret.
fn is_plain(path: &str) -> bool {
    path.len() <= LONGEST
        && !path.contains(|c: char| c.is_control() || "\\:*?\"<>|".contains(c))
        && path.split('/').all(is_open)
}

fn is_open(name: &str) -> bool {
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    const PRIVATE: [&str; 14] = [
        "auth",
        "token",
        "tokens",
        "password",
        "passwords",
        "service-account",
        "service_account",
        "serviceaccount",
        "private-key",
        "private_key",
        "privatekey",
        "_netrc",
        "credential",
        "secret",
    ];
    const KEYS: [&str; 11] =
        ["pem", "key", "p12", "pfx", "jks", "keystore", "tfvars", "tfstate", "backup", "kdbx", "env"];
    let lower = name.to_lowercase();
    let (stem, ending) = (lower.split('.').next().unwrap_or_default(), lower.rsplit_once('.').map(|(_, end)| end));
    let is_port = |name: &str| {
        let number = name.strip_prefix("com").or_else(|| name.strip_prefix("lpt"));
        number
            .is_some_and(|number| number.chars().count() == 1 && number.contains(|c: char| c.is_numeric() && c != '0'))
    };
    let is_short = lower.split('~').skip(1).any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    !name.is_empty()
        && name == name.trim()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !is_short
        && !DEVICES.contains(&stem)
        && !is_port(stem)
        && !PRIVATE.contains(&stem.strip_suffix('s').unwrap_or(stem))
        && !PRIVATE.contains(&stem)
        && !(stem.starts_with("id_") && ["rsa", "dsa", "ecdsa", "ed25519"].contains(&&stem[3..]))
        && !ending.is_some_and(|ending| KEYS.contains(&ending))
}

/// An address of the internet as it is asked, without anything that could say who asks.
fn address(url: &str) -> Option<String> {
    /// What a path cannot hold as it is.
    const PATH: &AsciiSet = &CONTROLS.add(b'"').add(b'<').add(b'>').add(b'`').add(b'{').add(b'}').add(b'^').add(b'|');
    let rest = url.get(..8).filter(|start| start.eq_ignore_ascii_case("https://")).map(|_| &url[8..])?;
    if url.len() > LONGEST || rest.contains(|c: char| c.is_whitespace() || c.is_control() || "\\?#".contains(c)) {
        return None;
    }
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, Some(port.parse::<u16>().ok().filter(|port| *port != 0)?)),
        None => (server, None),
    };
    let host = host.to_ascii_lowercase();
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let (start, last) = host.rsplit_once('.')?;
    let is_near = ["localhost", "local", "lan", "internal", "onion"].contains(&last) || host.ends_with(".home.arpa");
    // A name that ends in a number is an address, however it is written.
    let is_number = last.starts_with(|c: char| c.is_ascii_digit());
    let is_fine = match host.parse::<Ipv4Addr>() {
        Ok(at) => web::is_public(at.into()),
        Err(_) => host.len() <= 253 && !is_near && !is_number && is_label(last) && start.split('.').all(is_label),
    };
    let port = port.filter(|port| *port != 443).map(|port| format!(":{port}")).unwrap_or_default();
    is_fine.then(|| format!("https://{host}{port}/{}", utf8_percent_encode(path, PATH)))
}

/// What a source holds now, if the page may see it.
pub async fn read(app: &'static App, thread: ThreadId, spec: &SourceSpec) -> Option<Value> {
    let spec = check(spec.clone()).ok()?;
    let db = app.store.reader().ok()?;
    let thread = db.find::<Thread>(thread).ok()??;
    match spec {
        SourceSpec::Thread => Some(json!(Work {
            status: thread.status,
            archived: thread.archived,
            running_since: thread.running_since,
            updated_at: thread.updated_at,
        })),
        SourceSpec::File { path } => {
            let folder = projects::folder_of(&db.find::<Project>(thread.project_id?).ok()??).ok()?;
            let is_json = path.to_ascii_lowercase().ends_with(".json");
            check_text(app, &path)?;
            let bytes = spawn_blocking(move || file(Path::new(&folder), &path)).await.ok()??;
            decode(app, bytes, is_json)
        }
        SourceSpec::Https { url } => {
            check_text(app, &percent_decode_str(&url).decode_utf8().ok()?)?;
            decode(app, remote(&url).await?, true)
        }
    }
}

/// A file of the project itself: nothing on its way is a link, and it has no other name.
fn file(folder: &Path, path: &str) -> Option<Vec<u8>> {
    let mut place: PathBuf = folder.parent()?.canonicalize().ok()?.join(folder.file_name()?);
    let is_folder = |place: &Path| fs::symlink_metadata(place).is_ok_and(|found| found.is_dir());
    let (parents, name) = path.rsplit_once('/').map_or((None, path), |(parents, name)| (Some(parents), name));
    for part in [None].into_iter().chain(parents.into_iter().flat_map(|parents| parents.split('/')).map(Some)) {
        place.extend(part);
        if !is_folder(&place) {
            return None;
        }
    }
    let place = place.join(name);
    let is_sound = |found: &fs::Metadata| {
        found.is_file() && found.len() <= LARGEST as u64 && place.canonicalize().is_ok_and(|real| real == place)
    };
    if !is_sound(&fs::symlink_metadata(&place).ok()?) {
        return None;
    }
    let file = fs::File::open(&place).ok()?;
    // The one that was opened, whatever has its name by now.
    if !::host::is_only_name(&file, &place) {
        return None;
    }
    let mut bytes = vec![];
    file.take(LARGEST as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= LARGEST && is_sound(&fs::symlink_metadata(&place).ok()?)).then_some(bytes)
}

/// JSON of a server whose every address is one of the internet. It is asked at the one that was looked at.
async fn remote(url: &str) -> Option<Vec<u8>> {
    let asked = async || {
        policy::check(Rule::PreviewsRemoteResources)?;
        let request = Request::get(url).header(ACCEPT, "application/json").header(ACCEPT_ENCODING, "identity");
        let request = request.body(vec![])?;
        let uri = request.uri();
        let at = web::public(uri.host().unwrap_or_default(), uri.port_u16().unwrap_or(443)).await?;
        let Some(at) = at else { refuse!("it is on a private network.") };
        policy::check(Rule::PreviewsRemoteResources)?;
        Ok::<_, Error>(web::open_at(request, Some(at)).await?)
    };
    let answer =
        web::whole(async { asked().await.map_err(|error| anyhow::anyhow!("{error:?}")) }, LIMIT, LARGEST).await;
    let answer = answer.ok()?;
    let said = |name| answer.headers().get(name).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let kind = said(CONTENT_TYPE).split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let is_json = kind == "application/json" || kind.starts_with("application/") && kind.ends_with("+json");
    let is_plain = matches!(said(CONTENT_ENCODING), "" | "identity");
    let is_fine = answer.status() == StatusCode::OK
        && is_json
        && is_plain
        && policy::check(Rule::PreviewsRemoteResources).is_ok();
    is_fine.then(|| answer.into_body().to_vec())
}

/// None for a text that looks like it holds a secret, or holds one that is known.
fn check_text(app: &App, text: &str) -> Option<()> {
    (app.secrets.known.over(text) == text && veil::mask(text) == text).then_some(())
}

fn decode(app: &App, bytes: Vec<u8>, is_json: bool) -> Option<Value> {
    let text = String::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.contains(|c: char| c.is_ascii_control() && !"\t\n\r\u{7f}".contains(c)) {
        return None;
    }
    check_text(app, text)?;
    let looks_so = text.trim_start().starts_with(['[', '{']);
    if !is_json && !looks_so {
        return Some(text.into());
    }
    let hides_none = |text: &str| ::browser::masked_body(text) == text;
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return (!is_json && hides_none(text)).then(|| text.into());
    };
    // Again as it is read: a name or a secret can be written so that it does not look like one.
    let plain = value.to_string();
    check_text(app, &plain)?;
    hides_none(&plain).then(|| if is_json { value } else { text.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_could_hide_something_is_no_source() {
        let path = |path: &str| check(SourceSpec::File { path: path.into() }).is_ok();
        for bad in [
            "",
            "/x",
            "a//b",
            "./x",
            "a/../x",
            "file/",
            "C:/x",
            "a\\b",
            "a\0b",
            "x:stream",
            "NUL.txt",
            "x./a",
            "GIT~1/config",
            ".git/config",
            ".boite/state",
            "a/.ENV.dev",
            "a/.ssh/config",
            "credentials.json",
            "keys/id_rsa",
            "foo.pfx",
            "secret/file",
            "auth.json",
            "tokens/session",
            "prod.env",
            "com1.txt",
        ] {
            assert!(!path(bad), "{bad}");
        }
        assert!(path("report/été 1.txt") && path("author/keys.md") && path("common.json"));
    }

    #[test]
    fn an_address_is_public_and_says_nothing_of_whoever_asks() {
        for bad in [
            "http://example.org",
            "https://u:private@example.org",
            "https://@example.org",
            "https://example.org/?private",
            "https://example.org?",
            "https://example.org#",
            "https://example.org\\x",
            "https://localhost",
            "https://dev.localhost",
            "https://host.local",
            "https://host.internal",
            "https://localhost.",
            "https://0",
            "https://127.1",
            "https://0x7f000001",
            "https://0177.0.0.1",
            "https://10.0.0.1",
            "https://100.127.255.255",
            "https://169.254.169.254",
            "https://192.168.0.1",
            "https://224.0.0.1",
            "https://[::1]",
            "https://[::ffff:127.0.0.1]",
            "https://[2001:db8::1]",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
        assert_eq!(address("HTTPS://EXAMPLE.ORG:443").as_deref(), Some("https://example.org/"));
        assert_eq!(address("https://8.8.8.8:8443/é").as_deref(), Some("https://8.8.8.8:8443/%C3%A9"));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_has_one_name_and_no_link_leads_to_it() {
        let root = std::env::temp_dir().join(format!("boite-sources-{}", std::process::id())).join("project");
        fs::create_dir_all(root.join("reports")).unwrap();
        fs::write(root.join("reports/out.txt"), "public").unwrap();
        assert_eq!(file(&root, "reports/out.txt").as_deref(), Some(&b"public"[..]));
        std::os::unix::fs::symlink("reports", root.join("alias")).unwrap();
        std::os::unix::fs::symlink("reports/out.txt", root.join("linked.txt")).unwrap();
        for bad in ["alias/out.txt", "linked.txt", "reports", "missing.txt"] {
            assert_eq!(file(&root, bad), None, "{bad}");
        }
        fs::hard_link(root.join("reports/out.txt"), root.join("hard.txt")).unwrap();
        assert_eq!(file(&root, "hard.txt"), None);
        fs::write(root.join("large.txt"), vec![b'a'; LARGEST + 1]).unwrap();
        assert_eq!(file(&root, "large.txt"), None);
        fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }
}
