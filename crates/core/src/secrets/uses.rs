//! The two doors a value leaves by: a file of the conversation that git ignores, and a command it runs.
//!
//! Only this file can read a [`Value`]. All it may go wrong with is checked before the value moves, so that a use
//! that is refused costs nothing.

mod handed;

use super::{
    Loan,
    mask::{Known, Mask},
    wrong,
};
use crate::{
    error::{Error, Result, refuse},
    git::Git,
    router::Ctx,
};
use api::secrets::{CommandUse, Ran, Typed, WriteUse};
use handed::handed;
use host::{Captured, Recipient};
use serde_json::json;
use std::{
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;
use zeroize::Zeroizing;

pub const LARGEST: usize = 16 << 10;
/// What is kept of each output of a command.
const KEPT: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(10 * 60);
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// A key, in the one place that has it. It is wiped when it is dropped.
pub struct Value(Zeroizing<String>);

impl Value {
    /// Nothing for one of no length or of too much.
    pub fn new(typed: Typed) -> Option<Self> {
        Some(typed.open()).filter(|value| (1..=LARGEST).contains(&value.len())).map(Self)
    }

    /// From here on, whoever prints it prints its `name`.
    pub fn cover(&self, known: &Known, name: &str) {
        known.learn(name, &self.0);
    }
}

/// Puts `key=<value>` in a file that git ignores. Gives its path, and whether the key was there.
pub async fn write(cwd: &Path, asked: WriteUse, loan: Loan) -> Result<(PathBuf, bool)> {
    let WriteUse { path, key, allow_unignored } = asked;
    if !is_variable(&key) {
        return Err(not_a_variable("key"));
    }
    let file = inside(cwd, &path)?;
    let shown = shown(cwd, &file);
    let folder = file.parent().expect("a file has a folder");
    // As a path, whatever it starts with.
    let name = Path::new(".").join(file.file_name().expect("and a name"));
    // Where the file is: that may be a repository in the one of the conversation.
    let git = Git::at(folder);
    let is_so = async |args: &[&str]| -> Result<bool> {
        let args = args.iter().map(AsRef::as_ref).chain([name.as_os_str()]);
        Ok(git.finish(args, &[]).await?.status.success())
    };
    if is_so(&["ls-files", "--error-unmatch", "--"]).await? {
        let why = format!("{shown} is tracked by git, so the value would be committed");
        return Err(wrong("path", "a file git does not track", why));
    }
    // This command knows no other kind of path, and fails when it is told to take them as they are.
    if !allow_unignored && !is_so(&["--no-literal-pathspecs", "check-ignore", "-q", "--"]).await? {
        let why = format!("git does not ignore {shown}; add it to .gitignore or pass --allow-unignored");
        return Err(wrong("path", "a file git check-ignore ignores", why));
    }
    match put(&file, &key, loan) {
        // The system has something against a file of the person.
        Err(Error::Internal(error)) => {
            let expected = "a regular file inside the folder, not a link";
            Err(wrong("path", expected, format!("could not open {shown} ({error})")))
        }
        put => Ok((file, put?)),
    }
}

fn put(file: &Path, key: &str, loan: Loan) -> Result<bool> {
    let mut file = host::private_file(file)?;
    if !file.metadata()?.is_file() {
        return Err(wrong("path", "a file", "it is not a file"));
    }
    let mut before = Zeroizing::new(String::new());
    file.read_to_string(&mut before)?;
    let (after, is_there) = set(&before, key, &loan.value.0);
    loan.check()?;
    file.rewind()?;
    file.set_len(0)?;
    loan.given();
    file.write_all(after.as_bytes())?;
    Ok(is_there)
}

/// The text of a file of variables where every line that sets `key` gives it `value`, and one is added when there was
/// none. The other lines stay as they are, and so does what comes before the key in its own.
fn set(before: &str, key: &str, value: &str) -> (Zeroizing<String>, bool) {
    let end = if before.contains("\r\n") { "\r\n" } else { "\n" };
    let value = quoted(value);
    // Room for all of it at once: what grows leaves copies behind.
    let lines = before.split_inclusive('\n').count();
    let mut after = Zeroizing::new(String::with_capacity(before.len() + (lines + 1) * (key.len() + value.len() + 16)));
    let mut is_there = false;
    for line in before.split_inclusive('\n') {
        let start = line.trim_start();
        let name = start.strip_prefix("export").filter(|rest| rest.starts_with([' ', '\t'])).unwrap_or(start);
        let rest = name.trim_start().strip_prefix(key).filter(|rest| rest.trim_start().starts_with('='));
        let Some(rest) = rest else {
            after.push_str(line);
            continue;
        };
        is_there = true;
        after.push_str(&line[..line.len() - rest.len()]);
        after.push('=');
        after.push_str(&value);
        after.push_str(&line[line.trim_end_matches(['\r', '\n']).len()..]);
    }
    if !is_there {
        if !after.is_empty() && !after.ends_with('\n') {
            after.push_str(end);
        }
        for part in [key, "=", &value, end] {
            after.push_str(part);
        }
    }
    (after, is_there)
}

/// A value as a file of variables has it: in quotes when a reader would stop in the middle of it.
fn quoted(value: &str) -> Zeroizing<String> {
    let is_plain = |c: char| c > ' ' && c != '\x7f' && !"\"'#\\$`".contains(c);
    if value.chars().all(is_plain) {
        return Zeroizing::new(value.into());
    }
    let mut quoted = Zeroizing::new(String::with_capacity(2 * value.len() + 2));
    quoted.push('"');
    for c in value.chars() {
        match c {
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '"' | '\\' | '$' | '`' => quoted.extend(['\\', c]),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

pub fn not_a_variable(field: &str) -> Error {
    wrong(field, "^[A-Za-z_][A-Za-z0-9_]{0,127}$", "expected an env variable name, letters, digits and _")
}

fn is_variable(name: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (1..=128).contains(&name.len()) && name.chars().all(is_word) && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Where a file is or will be. Every link on the way is followed, and may not lead out of the folder.
fn inside(cwd: &Path, path: &str) -> Result<PathBuf> {
    let (root, wanted) = (root("path", cwd)?, cwd.join(path));
    let (Some(folder), Some(name)) = (wanted.parent(), wanted.file_name()) else {
        let expected = cwd.to_string_lossy();
        return Err(wrong("path", expected, "expected a file inside the conversation's folder"));
    };
    let Ok(folder) = folder.canonicalize() else {
        let expected = format!("an existing folder inside {}", root.display());
        return Err(wrong("path", expected, format!("the folder of {path} does not exist")));
    };
    let file = match folder.join(name) {
        file if file.is_file() => file.canonicalize()?,
        // To open one that leads nowhere would make what it leads to, wherever that is.
        file if file.exists() => return Err(wrong("path", "a file", format!("{path} is not a file"))),
        file if file.is_symlink() => {
            return Err(wrong("path", "a file or no file", format!("{path} is a link to a missing file")));
        }
        file => file,
    };
    if !file.starts_with(&root) {
        let expected = format!("a file inside {}", plain(root).display());
        return Err(wrong("path", expected, format!("{path} is outside the conversation's folder")));
    }
    Ok(plain(file))
}

/// The folder of a conversation, without its links.
fn root(field: &str, cwd: &Path) -> Result<PathBuf> {
    cwd.canonicalize().map_err(|_| {
        let expected = cwd.to_string_lossy();
        wrong(field, &*expected, format!("the conversation's folder {expected} does not exist"))
    })
}

/// A file as somebody in this folder calls it.
fn shown(cwd: &Path, file: &Path) -> String {
    let root = cwd.canonicalize().map(plain);
    let name = root.ok().and_then(|root| Some(file.strip_prefix(root).ok()?.to_path_buf()));
    name.as_deref().unwrap_or(file).to_string_lossy().replace('\\', "/")
}

/// Without the start that only the system understands and other programs do not.
fn plain(path: PathBuf) -> PathBuf {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\")).filter(|path| !path.starts_with("UNC"));
    short.map(PathBuf::from).unwrap_or(path)
}

/// Where a command runs, which is in the folder of its conversation.
fn folder(cwd: &Path, asked: &Path) -> Result<PathBuf> {
    let root = root("cwd", cwd)?;
    let (home, given) = (plain(root.clone()).display().to_string(), asked.display());
    let expected = format!("a folder inside {home}");
    let Ok(folder) = cwd.join(asked).canonicalize() else {
        return Err(wrong("cwd", expected, format!("{given} does not exist")));
    };
    if !folder.starts_with(root) {
        // The usual cause is a shell left in a scratch folder: the command itself may stay there.
        let why = format!(
            "{given} is outside the conversation's folder {home}; run it from {home} (cd there first), naming a program \
             or script elsewhere by absolute path. The ref was not used"
        );
        return Err(wrong("cwd", expected, why));
    }
    Ok(plain(folder))
}

/// Runs a command with the value in a variable of it, or with the value to read when it names none.
pub async fn run(ctx: Ctx, cwd: &Path, asked: CommandUse, loan: Loan) -> Result<Ran> {
    let limit = asked.timeout_ms.map_or(PATIENCE, Duration::from_millis);
    if asked.command.trim().is_empty() {
        return Err(wrong("command", "a program name or path", "expected the program to run"));
    }
    if asked.r#as.as_ref().is_some_and(|name| !is_variable(name)) {
        return Err(not_a_variable("as"));
    }
    if !(Duration::from_secs(1)..=LONGEST).contains(&limit) {
        let most = LONGEST.as_millis();
        return Err(wrong("timeoutMs", format!("1000..{most}"), format!("expected 1000 to {most}")));
    }
    let folder = folder(cwd, &asked.cwd)?;
    let command = |args: &[String]| {
        let mut command = Command::new(&asked.command);
        command.args(args).current_dir(&folder);
        if let Some(env) = &asked.env {
            command.env_clear().envs(env);
        }
        command
    };
    let left = ctx.app.hub.lock().departure(ctx.client);
    let home = plain(root("cwd", cwd)?);
    let launcher = host::launcher().filter(|_| asked.r#as.is_none());
    let to = |args| Recipient { home: &home, folder: &folder, program: &asked.command, args, env: asked.env.as_ref() };
    loan.is_for(&json!([asked.command, asked.args, folder]))?;
    let work = async {
        if let Some(args) = &asked.check_args {
            let checked = match launcher {
                Some(os) => handed(ctx, os, &to(args), limit, None).await?,
                None => capture(ctx, command(args), &[], limit, || {}).await?,
            };
            if checked.exit_code != Some(0) {
                let how = how(checked.exit_code, checked.timed_out);
                refuse!(
                    { "field": "checkArgs", "expected": "a recipient check that exits successfully" },
                    "recipient check {how}; fix its configuration and retry with the same ref"
                );
            }
        }
        if let Some(os) = launcher {
            return handed(ctx, os, &to(&asked.args), limit, Some(&loan)).await;
        }
        let mut command = command(&asked.args);
        let input = match &asked.r#as {
            Some(name) => {
                command.env(name, &*loan.value.0);
                &[][..]
            }
            None => loan.value.0.as_bytes(),
        };
        loan.check()?;
        capture(ctx, command, input, limit, || loan.given()).await
    };
    tokio::select! {
        ran = work => ran,
        // Nobody is there to hear how it went.
        () = left => refuse!("Whoever ran this is gone."),
    }
}

/// A command and what it said, without the values that this core knows.
async fn capture(ctx: Ctx, command: Command, input: &[u8], limit: Duration, started: impl FnOnce()) -> Result<Ran> {
    let mut has_started = false;
    let ran = host::capture(command, input, limit, KEPT, || {
        has_started = true;
        started();
    });
    let ran = ran.await.map_err(|error| match error {
        error if has_started => error.into(),
        error => wrong("command", "a program the conversation can run", format!("{error:#}; the ref was not used")),
    })?;
    Ok(said(&ctx.app.secrets.known, ran))
}

fn how(exit_code: Option<i32>, timed_out: bool) -> String {
    match exit_code {
        _ if timed_out => "timed out".into(),
        None => "was stopped".into(),
        Some(code) => format!("exited with code {code}"),
    }
}

/// What a command said, without the values that this core knows.
fn said(known: &Known, ran: Captured) -> Ran {
    let text = |bytes: Vec<u8>| {
        let mut mask = Mask::default();
        let text = mask.over(known, String::from_utf8_lossy(&Zeroizing::new(bytes)));
        // Where it was cut, there may be the start of a value.
        if ran.is_cut || ran.status.is_none() { text } else { text + &mask.rest(known) }
    };
    Ran {
        exit_code: ran.status.and_then(|status| status.code()),
        stdout: text(ran.stdout),
        stderr: text(ran.stderr),
        truncated: ran.is_cut,
        timed_out: ran.status.is_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_set_where_it_is() {
        let cases = [
            ("", "A=k\n", false),
            ("B=1", "B=1\nA=k\n", false),
            ("AA=1\n#A=2\n", "AA=1\n#A=2\nA=k\n", false),
            ("B=1\r\n", "B=1\r\nA=k\r\n", false),
            ("A=old\r\nB=1\r\n", "A=k\r\nB=1\r\n", true),
            ("  export A = old # why\nB=1\nA=", "  export A=k\nB=1\nA=k", true),
            ("exportA=1\n", "exportA=1\nA=k\n", false),
        ];
        for (before, after, is_there) in cases {
            let (text, was_there) = set(before, "A", "k");
            assert_eq!((text.as_str(), was_there), (after, is_there), "{before:?}");
        }
    }

    #[test]
    fn a_value_is_quoted_when_it_has_to_be() {
        assert_eq!(*quoted("sk-é_9/+="), "sk-é_9/+=");
        assert_eq!(*quoted("a b"), "\"a b\"");
        assert_eq!(*quoted("1\r\n$'\"`\\#"), r#""1\r\n\$'\"\`\\#""#);
        assert!(is_variable("_a1") && !is_variable("1a") && !is_variable("a-b") && !is_variable(""));
    }
}
