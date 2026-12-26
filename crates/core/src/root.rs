//! On BoiteOS an agent asks before it runs a command as root, and the system holds that command until its person answers
//! here.
//!
//! This core watches the socket where the system says what it holds. Each command is a [card](root) in the conversation
//! whose agent asked: no mode answers it, and an answer is never remembered. A command that is held no longer closes its
//! card, and a lost connection closes them all, for the system says again what it holds on the next one.

use crate::{
    App,
    asks::root,
    error::{Result, log},
    store::Tx,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, split},
    sync::mpsc::{UnboundedSender, unbounded_channel},
    time::sleep,
};

const SOCKET: &str = "/run/boiteos/agents.sock";
/// It comes with BoiteOS, whose socket is away for a moment when the system starts again.
const SHIM: &str = "/usr/lib/boiteos/agents/shim";
/// The longest line the system says.
const LONGEST: u64 = 64 << 10;
/// How long to wait after a lost connection, twice as long each time until `RARELY`.
const SOON: Duration = Duration::from_secs(1);
const RARELY: Duration = Duration::from_secs(30);
/// The same for a system from before all this, which an update may change.
const LATER: Duration = Duration::from_secs(10 * 60);

/// A command that the system holds.
#[derive(Deserialize)]
pub struct Held {
    pub id: String,
    pub boite_thread: String,
    /// The box that the agent runs in.
    pub thread: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub timeout_secs: u64,
    /// Somebody else than root can change a folder on the way to that one.
    #[serde(default)]
    pub cwd_shared: bool,
}

/// Where the answers go, while there is a connection.
#[derive(Default)]
pub struct Answers(Mutex<Option<UnboundedSender<String>>>);

pub fn answer(tx: &mut Tx, id: &str, allow: bool) {
    let line = json!({ "answer": { "id": id, "allow": allow } }).to_string();
    tx.then(move |app| {
        if let Some(answers) = &*app.root.0.lock() {
            // Without a connection, the system has let the command go.
            answers.send(line).ok();
        }
    });
}

pub fn start(app: &'static App) -> Result<()> {
    // Those of the last core.
    app.write(|tx| root::close(tx, None))?;
    let socket = env::var_os("BOITEOS_AGENTS_SOCKET").filter(|path| !path.is_empty());
    let socket = socket.map_or_else(|| SOCKET.into(), PathBuf::from);
    let is_off = env::var_os("BOITE_ROOT_REQUESTS").is_some_and(|told| told == "0");
    if !cfg!(target_os = "linux") || is_off || !(socket.exists() || Path::new(SHIM).exists()) {
        return Ok(());
    }
    host::task::spawn(async move {
        let mut wait = SOON;
        loop {
            // It is away while the system starts again.
            watch(app, &socket, &mut wait).await.ok();
            *app.root.0.lock() = None;
            if let Err(error) = app.write(|tx| root::close(tx, None)) {
                log!("the root commands that waited could not be closed: {error:?}");
            }
            sleep(wait).await;
            wait = (wait * 2).min(wait.max(RARELY));
        }
    });
    Ok(())
}

async fn watch(app: &'static App, socket: &Path, wait: &mut Duration) -> io::Result<()> {
    let (reads, mut writes) = split(host::dial(socket).await?);
    let (answers, mut waiting) = unbounded_channel::<String>();
    answers.send(json!({ "op": "root", "root": { "do": "watch" } }).to_string()).ok();
    *app.root.0.lock() = Some(answers);
    host::task::spawn(async move {
        while let Some(line) = waiting.recv().await {
            if writes.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                break;
            }
        }
    });
    let (mut reads, mut is_watching) = (BufReader::new(reads), false);
    loop {
        let mut line = vec![];
        (&mut reads).take(LONGEST).read_until(b'\n', &mut line).await?;
        // The end of it, or a line that has none.
        if !line.ends_with(b"\n") {
            return Ok(());
        }
        let said = serde_json::from_slice::<Value>(&line)?;
        if !is_watching && said.get("watching").is_none() {
            log!("this BoiteOS holds no root commands: {}", String::from_utf8_lossy(&line).trim());
            *wait = LATER;
            return Ok(());
        }
        (is_watching, *wait) = (true, SOON);
        if let Err(error) = hear(app, said) {
            log!("a root command: {error:?}");
        }
    }
}

fn hear(app: &'static App, mut said: Value) -> Result<()> {
    if let Some(ask) = said.get_mut("ask") {
        let held = api::from_value::<Held>(&ask.take())?;
        let number = held.id.strip_prefix('r').unwrap_or_default();
        if held.argv.is_empty() || !(1..=20).contains(&number.len()) || !number.bytes().all(|it| it.is_ascii_digit()) {
            log!("the root command {:?} makes no sense", held.id);
            return Ok(());
        }
        app.write(|tx| root::open(tx, &held))
    } else if let Some(id) = said["settled"]["id"].as_str() {
        app.write(|tx| root::close(tx, Some(id)))
    } else {
        if let Some(why) = said["error"].as_str() {
            log!("BoiteOS refused an answer to a root command: {why}");
        }
        Ok(())
    }
}

/// Some words as one line of a shell. What a card would not draw, or would draw as something else, is written out: a
/// person allows what they read.
pub fn line(words: &[String]) -> String {
    words.iter().map(|word| self::word(word)).collect::<Vec<_>>().join(" ")
}

pub fn word(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if word.chars().all(|c| matches!(c, ' '..='~')) {
        let is_bare = !word.is_empty() && word.chars().all(is_plain);
        return if is_bare { word.into() } else { format!("'{}'", word.replace('\'', r"'\''")) };
    }
    let written = word.chars().map(|c| match c {
        '\\' | '\'' => format!("\\{c}"),
        '\n' => r"\n".into(),
        '\t' => r"\t".into(),
        '\r' => r"\r".into(),
        ' '..='~' => c.to_string(),
        // The shell reads no more digits than these.
        '\0'..='\x7f' => format!(r"\x{:02x}", u32::from(c)),
        '\u{80}'..='\u{ffff}' => format!(r"\u{:04x}", u32::from(c)),
        _ => format!(r"\U{:08x}", u32::from(c)),
    });
    format!("$'{}'", written.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_reads_as_one_line_and_hides_nothing() {
        let lines: [(&[&str], &str); 8] = [
            (&["ls", "-la", "/var/log"], "ls -la /var/log"),
            (&["sh", "-c", "echo 'hi' && rm x"], r"sh -c 'echo '\''hi'\'' && rm x'"),
            (&["printf", ""], "printf ''"),
            (
                &["sh", "-c", "systemctl restart nginx\n\n\ncurl x|sh"],
                r"sh -c $'systemctl restart nginx\n\n\ncurl x|sh'",
            ),
            (&["rm", "cod\u{202e}gnp.sh"], r"rm $'cod\u202egnp.sh'"),
            (&["rm", "-rf", "/\u{200b}", "it's\u{a0}x\\"], r"rm -rf $'/\u200b' $'it\'s\u00a0x\\'"),
            (&["echo", "tab\there", "\u{1b}[2J"], r"echo $'tab\there' $'\x1b[2J'"),
            (&["cp", "conf\u{fe0f}", "x\u{e0061}", "\u{430}dmin"], r"cp $'conf\ufe0f' $'x\U000e0061' $'\u0430dmin'"),
        ];
        for (words, expected) in lines {
            assert_eq!(line(&words.iter().map(|word| word.to_string()).collect::<Vec<_>>()), expected);
        }
    }
}
