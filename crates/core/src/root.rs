//! On BoiteOS an agent asks before it runs a command as root, and the system holds that command until its person answers
//! here.
//!
//! This core watches the socket where the system says what it holds. Each command is a [card](root) in the conversation
//! whose agent asked: no mode answers it, and an answer is never remembered. A command that is held no longer closes its
//! card, and a lost connection closes them all, for the system says again what it holds on the next one.

use crate::{
    App,
    asks::root,
    boiteos::{self, News},
    error::{Result, log},
    store::Tx,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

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
    let Some(socket) = boiteos::socket() else { return Ok(()) };
    boiteos::watch(socket, "root", move |news| {
        let heard = match news {
            News::Open(answers) => {
                *app.root.0.lock() = Some(answers);
                Ok(())
            }
            News::Said(said) => hear(app, said),
            News::Lost => {
                *app.root.0.lock() = None;
                app.write(|tx| root::close(tx, None))
            }
        };
        if let Err(error) = heard {
            log!("a root command: {error:?}");
        }
    });
    Ok(())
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
