//! Reads the manifest of a plugin out of its git repository, and nothing else.
//!
//! One commit is fetched into an empty repository, two or three files are read out of it as they are, and it goes
//! again: nothing is checked out and nothing of the plugin runs. Only https gets to git, for the other transports are
//! where an address becomes a command, a file of this machine or a window that asks for a password. The configuration
//! of the person is not read either: it can turn one address into another.

use super::{
    manifest::{Checked, FILE, LARGEST, Place, bytes, https},
    pages::{self, Pages},
};
use crate::{
    App,
    error::{Error, Result, refuse},
    token,
};
use api::plugins::{Manifest, Source};
use host::Captured;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;

/// For each run of git.
const LIMIT: Duration = Duration::from_secs(60);
const NOWHERE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
/// Where a repository is while it is read.
pub const FOLDER: &str = ".fetch-";

const ADDRESS: &str =
    "an https URL of a git repository, such as https://github.com/owner/repo, or owner/repo for GitHub";
const COMMIT: &str = "a branch, tag or commit: letters, digits, ., _, / and -, not starting with - or holding ..";

/// What a person means by what they pasted.
#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    pub url: String,
    pub at: String,
    /// It is from the address of a file: only the repository tells where the branch ends and the path begins.
    pub has_path: bool,
}

/// Reads an address the way people share a repository: a page of it, `owner/repo` or what they clone.
pub fn asked(url: &str, at: Option<&str>) -> Result<Asked> {
    let wrong = |found: &str| Err(Error::Invalid(format!("plugin url must be {ADDRESS}{found}")));
    let text = url.trim();
    if text.is_empty() || text.len() > 2048 {
        return wrong("");
    }
    let text = whole_address(text);
    if let Err(found) = https(&text) {
        return wrong(&format!(", found {found}"));
    }
    let uri: hyper::Uri = text.parse()?;
    let host = uri.authority().map_or("", |place| place.as_str()).to_ascii_lowercase();
    let mut path = uri.path().trim_end_matches('/');
    let named = page(path);
    if let Some((repository, ..)) = named {
        path = repository;
    } else if ["github.com", "www.github.com"].contains(&host.as_str()) {
        path = path.match_indices('/').nth(2).map_or(path, |(end, _)| &path[..end]);
    }
    if path.is_empty() {
        return wrong(", found no repository path");
    }
    let named = named.map(|(_, at, has_path)| {
        let at = percent_encoding::percent_decode_str(at).decode_utf8_lossy();
        (at.strip_suffix(&format!("/{FILE}")).unwrap_or(&at).to_string(), has_path)
    });
    let given = at.map(str::trim).filter(|at| !at.is_empty()).map(|at| (at.to_string(), false));
    let (at, has_path) = given.or(named).unwrap_or_else(|| ("HEAD".into(), false));
    if !is_commit(&at) {
        let found = json!(at.chars().take(80).collect::<String>());
        return Err(Error::Invalid(format!("plugin ref must be {COMMIT}, found {found}")));
    }
    Ok(Asked { url: format!("https://{}{path}", host.trim_end_matches(":443")), at, has_path })
}

fn whole_address(text: &str) -> String {
    if let Some((host, path)) = text.strip_prefix("git@").and_then(|rest| rest.split_once(':')) {
        return format!("https://{host}/{path}");
    }
    let Some((first, rest)) = text.split_once('/') else { return text.into() };
    let is_short = |name: &str| name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    let is_owner = |name: &str| !name.is_empty() && !name.contains(['.', '_']) && is_short(name);
    if is_owner(first) && !rest.is_empty() && is_short(rest) {
        return format!("https://github.com/{text}");
    }
    let host = first.split(':').next().unwrap_or(first);
    if host.contains('.') && is_short(host) { format!("https://{text}") } else { text.into() }
}

/// The repository, the commit and whether a path may follow it, for the pages that GitHub, GitLab and Gitea have.
fn page(path: &str) -> Option<(&str, &str, bool)> {
    const FIRST: &[(&str, bool)] = &[
        ("tree/", true),
        ("blob/", true),
        ("commit/", false),
        ("releases/tag/", false),
        ("src/branch/", true),
        ("src/tag/", true),
        ("src/commit/", true),
    ];
    const SECOND: &[(&str, bool)] =
        &[("tree/", true), ("blob/", true), ("commit/", false), ("tags/", false), ("releases/", false)];
    let of = |repository, rest: &'_ str, pages: &[(&str, bool)]| {
        let (start, has_path) = pages.iter().find(|(start, _)| rest.len() > start.len() && rest.starts_with(start))?;
        Some((repository, start.len(), *has_path))
    };
    let (end, _) = path.match_indices('/').nth(2)?;
    let parts = of(&path[..end], &path[end + 1..], FIRST).map(|found| (found, end + 1)).or_else(|| {
        let at = path.find("/-/")?;
        of(&path[..at], &path[at + 3..], SECOND).map(|found| (found, at + 3))
    });
    parts.map(|((repository, skip, has_path), from)| (repository, &path[from + skip..], has_path))
}

fn is_commit(at: &str) -> bool {
    at.len() <= 200
        && at.starts_with(|c: char| c.is_ascii_alphanumeric())
        && at.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !at.contains("..")
        && !at.ends_with('/')
        && !at.ends_with(".lock")
}

/// Whether two addresses are of one repository.
pub fn is_same(a: &str, b: &str) -> bool {
    let key = |url: &str| {
        let uri = url.parse::<hyper::Uri>().ok()?;
        let path = uri.path().trim_end_matches('/');
        Some((uri.authority()?.as_str().to_ascii_lowercase(), path.strip_suffix(".git").unwrap_or(path).to_string()))
    };
    a == b || key(a).is_some_and(|a| key(b) == Some(a))
}

/// What a repository has at one commit.
pub struct Found {
    pub source: Source,
    pub manifest: Checked<Manifest>,
    /// The files of its interface.
    pub pages: Checked<Pages>,
}

pub async fn read(app: &'static App, asked: Asked) -> Result<Found> {
    let plugins = app.dir.join("plugins");
    fs::create_dir_all(&plugins)?;
    let copy = Copy { folder: plugins.join(format!("{FOLDER}{}", token::id::<12>(""))), url: asked.url, plugins };
    copy.read(asked.at, asked.has_path).await
}

/// The repository, as long as it is needed here.
struct Copy {
    url: String,
    plugins: PathBuf,
    folder: PathBuf,
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Copy {
    async fn read(&self, mut at: String, has_path: bool) -> Result<Found> {
        let url = &self.url;
        let made = self.git(&["init", "--bare", "--quiet", &self.folder.to_string_lossy()]).await?;
        if !succeeded(&made) {
            refuse!("git init failed in {}: {}", self.plugins.display(), complaint(&made));
        }
        if has_path && at.contains('/') {
            let listed = self.git(&["ls-remote", "--heads", "--tags", "--refs", url]).await?;
            if succeeded(&listed) {
                at = branch(&at, &String::from_utf8_lossy(&listed.stdout)).unwrap_or(at);
            }
        }
        let fetched = self.inside(&["fetch", "--depth", "1", "--no-tags", "--quiet", url, &at]).await?;
        if !succeeded(&fetched) {
            let why = format!("git could not fetch {at} from {url}: {}", complaint(&fetched));
            return Err(Error::Because(why, json!({ "url": url, "ref": at, "reason": "unreachable" })));
        }
        let commit = self.inside(&["rev-parse", "--verify", "--quiet", "FETCH_HEAD^{commit}"]).await?;
        let commit = String::from_utf8_lossy(&commit.stdout).trim().to_string();
        if commit.len() < 40 {
            refuse!("{at} of {url} does not name a commit");
        }
        let source = Source { url: url.clone(), at, commit };
        let place = Place::repository();
        let text = match self.file(&source.commit, FILE, LARGEST).await? {
            Ok(text) => text,
            Err(None) => {
                let wanted = format!("a {FILE} at the root of the repository");
                let manifest = Err(place.refusal("(file)", wanted, "nothing"));
                return Ok(Found { source, manifest, pages: Ok(Pages::default()) });
            }
            Err(Some(size)) => {
                let short = &source.commit[..7];
                refuse!("{FILE} at {short} is {size} bytes, past the {LARGEST} a manifest may take")
            }
        };
        let manifest = place.read(&text);
        let pages = match &manifest {
            Ok(manifest) => self.interface(&source.commit, manifest).await?,
            Err(_) => Ok(Pages::default()),
        };
        Ok(Found { source, manifest, pages })
    }

    /// What its manifest names for the window of the app.
    async fn interface(&self, commit: &str, manifest: &Manifest) -> Result<Checked<Pages>> {
        let mut found = Pages::default();
        for (kind, path) in manifest.provides.ui.iter().flat_map(pages::files) {
            match self.file(commit, path, kind.largest()).await? {
                Ok(text) => *found.of(kind) = Some(text),
                Err(size) => {
                    let most = kind.largest();
                    let expected = format!("a file of the repository at this commit, at most {most} bytes");
                    let size = size.map_or_else(|| "no file".into(), bytes);
                    let is = Value::String(format!("{size} at {path}"));
                    return Ok(Place::repository().refuse(&format!("provides.ui.{}", kind.name()), expected, Some(&is)));
                }
            }
        }
        Ok(Ok(found))
    }

    /// A file at a commit, or its size when it is too large, or none when it is not there.
    async fn file(&self, commit: &str, path: &str, largest: usize) -> Result<Result<String, Option<usize>>> {
        let blob = format!("{commit}:{path}");
        let size = self.inside(&["cat-file", "-s", &blob]).await?;
        let size = String::from_utf8_lossy(&size.stdout).trim().parse::<usize>();
        let size = match size {
            Err(_) => return Ok(Err(None)),
            Ok(size) if size > largest => return Ok(Err(Some(size))),
            Ok(size) => size,
        };
        let read = self.inside(&["cat-file", "blob", &blob]).await?;
        if !succeeded(&read) || read.stdout.len() != size {
            refuse!("git could not read {path} at {}: {}", &commit[..7], complaint(&read));
        }
        Ok(Ok(String::from_utf8_lossy(&read.stdout).into_owned()))
    }

    async fn inside(&self, args: &[&str]) -> Result<Captured> {
        let folder = self.folder.to_string_lossy();
        self.git(&[&["--git-dir", &*folder], args].concat()).await
    }

    async fn git(&self, args: &[&str]) -> Result<Captured> {
        let mut command = Command::new("git");
        command.current_dir(&self.plugins);
        for (name, _) in env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        let ours = |setting: &str| ["-c".to_string(), setting.to_string()];
        command.args(["protocol.allow=never", "protocol.https.allow=always", "credential.helper="].iter().flat_map(|s| ours(s)));
        command.args(["core.askPass=", "core.fsmonitor=", "core.longpaths=true"].iter().flat_map(|setting| ours(setting)));
        // Where the tests have what the internet has: `<folder>/<host>/<path>`.
        if let Some(folder) = env::var_os("BOITE_GIT").filter(|_| cfg!(debug_assertions)) {
            command.args(ours(&format!("url.file://{}/.insteadOf=https://", Path::new(&folder).display())));
            command.args(ours("protocol.file.allow=always"));
        }
        command.args(args);
        for (name, value) in [
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GCM_INTERACTIVE", "never"),
            ("GIT_ASKPASS", ""),
            ("SSH_ASKPASS", ""),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", NOWHERE),
            ("GIT_CONFIG_SYSTEM", NOWHERE),
        ] {
            command.env(name, value);
        }
        let ended = host::capture(command, &[], LIMIT, usize::MAX, || {}).await.map_err(|error| {
            let why = format!("git did not start ({error:#}): adding a plugin from a URL needs git on PATH");
            Error::Because(why, json!({ "reason": "gitMissing" }))
        })?;
        if ended.status.is_none() {
            let what = args.iter().find(|arg| !arg.starts_with('-') && !arg.contains(FOLDER)).unwrap_or(&"");
            let why = format!("git {what} did not finish within {} seconds", LIMIT.as_secs());
            return Err(Error::Because(why, json!({ "url": self.url, "reason": "timeout" })));
        }
        Ok(ended)
    }
}

fn succeeded(ended: &Captured) -> bool {
    ended.status.is_some_and(|status| status.success())
}

/// The first line that says something.
fn complaint(ended: &Captured) -> String {
    let said = String::from_utf8_lossy(&ended.stderr);
    let line = said.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("hint:"));
    let code = ended.status.and_then(|status| status.code()).unwrap_or_default();
    line.map_or_else(|| format!("exit {code}"), Into::into)
}

/// The branch or the tag at the start of `main/README.md`: the longest that there is.
fn branch(path: &str, listed: &str) -> Option<String> {
    let names: Vec<_> = listed
        .lines()
        .filter_map(|line| line.split_once('\t')?.1.trim().strip_prefix("refs/")?.split_once('/'))
        .map(|(_, name)| name)
        .collect();
    let ends = path.match_indices('/').map(|(end, _)| end).chain([path.len()]);
    let known = ends.map(|end| &path[..end]).rfind(|start| names.contains(start));
    let first = path.split('/').next().filter(|first| {
        (7..=64).contains(&first.len()) && first.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    known.or(first).map(Into::into)
}

/// Removes what a core left that was stopped while it read one.
pub fn sweep(plugins: &Path) {
    for entry in fs::read_dir(plugins).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(FOLDER) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(url: &str, at: Option<&str>) -> (String, String, bool) {
        let Asked { url, at, has_path } = asked(url, at).unwrap();
        (url, at, has_path)
    }

    #[test]
    fn an_address_is_read_the_way_it_is_shared() {
        let hub = "https://github.com/owner/repo";
        for (url, at, has_path) in [
            ("owner/repo", "HEAD", false),
            ("git@github.com:owner/repo", "HEAD", false),
            ("github.com/owner/repo/issues/4", "HEAD", false),
            ("https://GitHub.com/owner/repo/?tab=readme#top", "HEAD", false),
            ("https://github.com/owner/repo/tree/feature/x", "feature/x", true),
            ("https://github.com/owner/repo/blob/main/boite-plugin.json", "main", true),
            ("https://github.com/owner/repo/releases/tag/v1.2.0", "v1.2.0", false),
            ("https://github.com/owner/repo/commit/abc1234", "abc1234", false),
        ] {
            assert_eq!(is(url, None), (hub.into(), at.into(), has_path), "{url}");
        }
        assert_eq!(is("https://github.com/owner/repo/tree/main", Some("v2")), (hub.into(), "v2".into(), false));
        let lab = "https://gitlab.com/group/sub/repo";
        assert_eq!(is(&format!("{lab}/-/tree/main/docs"), None), (lab.into(), "main/docs".into(), true));
        assert_eq!(is("codeberg.org/a/b/src/branch/dev", None), ("https://codeberg.org/a/b".into(), "dev".into(), true));
        for wrong in ["", "http://a.b/c/d", "https://me:secret@a.b/c", "https://a.b", "file:///etc", "ext::sh -c id"] {
            assert!(matches!(asked(wrong, None), Err(Error::Invalid(_))), "{wrong}");
        }
        for wrong in ["-x", "a..b", "a.lock", "a b", "a/"] {
            assert!(matches!(asked("owner/repo", Some(wrong)), Err(Error::Invalid(_))), "{wrong}");
        }
        assert!(is_same("https://GitHub.com/a/b.git", "https://github.com/a/b/"));
        assert!(!is_same("https://github.com/a/b", "https://github.com/a/c"));
    }

    #[test]
    fn a_branch_with_a_slash_is_told_from_the_path_after_it() {
        let listed = "a\trefs/heads/main\nb\trefs/heads/feature/x\nc\trefs/tags/v1\n";
        assert_eq!(branch("feature/x/docs/README.md", listed).unwrap(), "feature/x");
        assert_eq!(branch("v1/README.md", listed).unwrap(), "v1");
        assert_eq!(branch("abcdef1/README.md", listed).unwrap(), "abcdef1");
        assert_eq!(branch("other/README.md", listed), None);
    }
}
