//! The two doors a value leaves by: a file of the conversation that git ignores, and a command it runs.
//!
//! Only this file can read a [`Value`]. All it may go wrong with is checked before the value moves, so that a use
//! that is refused costs nothing.

use super::{
    Loan,
    mask::{Known, Mask},
};
use crate::{
    error::{Error, Result, refuse},
    git::Git,
    router::Ctx,
};
use api::secrets::{CommandUse, Ran, Typed, WriteUse};
use std::{
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;
use zeroize::Zeroizing;

const LARGEST: usize = 16 << 10;
/// What is kept of each output of a command.
const KEPT: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(10 * 60);
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// A key, in the one place that has it. It is wiped when it is dropped.
pub struct Value(Zeroizing<String>);

impl Value {
    pub fn new(typed: Typed) -> Result<Self> {
        let value = typed.open();
        if value.is_empty() || value.len() > LARGEST {
            refuse!("A key has 1 to {LARGEST} bytes.");
        }
        Ok(Self(value))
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
        refuse!("{key:?} cannot be the name of a variable: it takes letters, digits and _.");
    }
    let file = inside(cwd, &path)?;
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
        refuse!("Git tracks {path}, so the key would be committed.");
    }
    // This command knows no other kind of path, and fails when it is told to take them as they are.
    if !allow_unignored && !is_so(&["--no-literal-pathspecs", "check-ignore", "-q", "--"]).await? {
        refuse!("Git does not ignore {path}: add it to .gitignore, or pass --allow-unignored.");
    }
    match put(&file, &key, loan) {
        // The system has something against a file of the person.
        Err(Error::Internal(error)) => refuse!("{path} could not be written: {error}."),
        put => Ok((file, put?)),
    }
}

fn put(file: &Path, key: &str, loan: Loan) -> Result<bool> {
    let mut file = host::private_file(file)?;
    if !file.metadata()?.is_file() {
        refuse!("It is not a file.");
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

fn is_variable(name: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (1..=128).contains(&name.len()) && name.chars().all(is_word) && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Where a file is or will be. Every link on the way is followed, and may not lead out of the folder.
fn inside(cwd: &Path, path: &str) -> Result<PathBuf> {
    let wanted = cwd.join(path);
    let (Some(folder), Some(name)) = (wanted.parent(), wanted.file_name()) else {
        refuse!("{path:?} is not a file.");
    };
    let Ok(folder) = folder.canonicalize() else { refuse!("The folder of {path} does not exist.") };
    let file = match folder.join(name) {
        file if file.is_file() => file.canonicalize()?,
        // To open one that leads nowhere would make what it leads to, wherever that is.
        file if file.is_symlink() => refuse!("{path} is a link, and not to a file."),
        file if file.exists() => refuse!("{path} is not a file."),
        file => file,
    };
    if !file.starts_with(cwd.canonicalize()?) {
        refuse!("{path} is outside the folder of this conversation.");
    }
    Ok(plain(file))
}

/// Without the start that only the system understands and other programs do not.
fn plain(path: PathBuf) -> PathBuf {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\")).filter(|path| !path.starts_with("UNC"));
    short.map(PathBuf::from).unwrap_or(path)
}

/// Where a command runs, which is in the folder of its conversation.
fn folder(cwd: &Path, asked: &Path) -> Result<PathBuf> {
    let asked = cwd.join(asked);
    let Ok(folder) = asked.canonicalize() else { refuse!("{} does not exist.", asked.display()) };
    if !folder.starts_with(cwd.canonicalize()?) {
        refuse!(
            "{} is outside the folder of this conversation. Run it from {}, and name a program elsewhere by its whole \
             path. The key was not used.",
            asked.display(),
            cwd.display()
        );
    }
    Ok(plain(folder))
}

/// Runs a command with the value in a variable of it, or with the value to read when it names none.
pub async fn run(ctx: Ctx, cwd: &Path, asked: CommandUse, loan: Loan) -> Result<Ran> {
    let limit = asked.timeout_ms.map_or(PATIENCE, Duration::from_millis);
    if asked.command.trim().is_empty() {
        refuse!("There is no command to run.");
    }
    if let Some(name) = asked.r#as.as_ref().filter(|name| !is_variable(name)) {
        refuse!("{name:?} cannot be the name of a variable: it takes letters, digits and _.");
    }
    if !(Duration::from_secs(1)..=LONGEST).contains(&limit) {
        refuse!("A command gets 1 second to 1 hour.");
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
    let work = async {
        if let Some(args) = &asked.check_args {
            let checked = capture(ctx, command(args), &[], limit, || {}).await?;
            match checked.exit_code {
                Some(0) => {}
                code => {
                    let how = code.map_or_else(|| "was stopped".into(), |code| format!("ended with code {code}"));
                    refuse!("The check of {} {how}. The key was not used: try again with it.", asked.command);
                }
            }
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
        error => Error::Refused(format!("{error:#}. The key was not used.")),
    })?;
    let known = &ctx.app.secrets.known;
    let text = |bytes: Vec<u8>| {
        let mut mask = Mask::default();
        let text = mask.over(known, String::from_utf8_lossy(&Zeroizing::new(bytes)));
        // Where it was cut, there may be the start of a value.
        if ran.is_cut || ran.status.is_none() { text } else { text + &mask.rest(known) }
    };
    Ok(Ran {
        exit_code: ran.status.and_then(|status| status.code()),
        stdout: text(ran.stdout),
        stderr: text(ran.stderr),
        truncated: ran.is_cut,
        timed_out: ran.status.is_none(),
    })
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
