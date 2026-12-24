//! Where a command of `agent-desktop` goes on a Mac. The programs of a conversation stand among those of the person
//! there: each command has to name one the conversation started, and the lists show no other.

use super::shared::{has, options, values};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

/// Those that go nowhere.
const NOWHERE: &[&str] = &["status", "permissions", "session", "trace", "list-displays", "list-apps", "list-windows"];
/// Those whose first word is a ref.
const ON_REF: &[&str] = &[
    "click",
    "right-click",
    "set-value",
    "clear",
    "select",
    "toggle",
    "check",
    "uncheck",
    "expand",
    "collapse",
    "scroll",
    "scroll-to",
    "get",
    "is",
];
/// What `wait` looks for in the program in front, whatever window it is given: only `--app` says another.
const BY_APP: &[&str] = &["--window", "--text", "--surface", "--menu", "--menu-closed"];

/// A window as `list-windows` tells of it.
#[derive(Deserialize)]
pub struct Listed {
    id: String,
    pid: u32,
    app_name: Option<String>,
    title: Option<String>,
}

/// Whether the windows have to be known to say where a command goes.
pub fn names_one(words: &[String]) -> bool {
    words[0] == "close-app" || has(words, "--app") || has(words, "--window-id")
}

/// The windows in what `list-windows` says.
pub fn windows(output: &str) -> Vec<Listed> {
    #[derive(Deserialize)]
    struct Answer {
        data: Vec<Listed>,
    }
    serde_json::from_str(output).map_or_else(|_| vec![], |Answer { data }| data)
}

/// Refuses a command that would reach a program of the person. `own` are the processes of the conversation.
pub fn refuse(words: &[String], windows: &[Listed], own: &HashSet<u32>) -> Result<()> {
    let command = words[0].as_str();
    if NOWHERE.contains(&command) {
        return Ok(());
    }
    let (rest, value) = (&options(words)[1..], |option| values(words, option).into_iter().flatten().next());
    let window = value("--window-id");
    if let Some(id) = window
        && !windows.iter().any(|window| window.id == id && own.contains(&window.pid))
    {
        let its: Vec<_> = windows.iter().filter(|window| own.contains(&window.pid)).map(told).collect();
        let its = if its.is_empty() { String::new() } else { format!("; its windows: {}", its.join(", ")) };
        bail!("window {id} is not one of this conversation's apps{its}");
    }
    let named = if command == "close-app" { rest.iter().find(|word| !word.starts_with('-')) } else { None };
    if let Some(app) = named.map(String::as_str).or(value("--app")) {
        return only_own(app, windows, own);
    }
    let by_app = BY_APP.iter().find(|option| command == "wait" && has(words, option));
    if let Some(option) = by_app {
        let why = "it ignores --window-id and watches the user's front app";
        bail!("wait {option} needs --app naming an app this conversation started: {why}");
    }
    // A ref comes from a snapshot, which reached only a program of the conversation.
    let is_there = window.is_some()
        || match command {
            "snapshot" => value("--root").is_some_and(is_ref),
            "wait" => {
                let is_time = |word: &String| word.bytes().all(|letter| letter.is_ascii_digit());
                value("--element").is_some_and(is_ref) || matches!(rest, [time] if is_time(time))
            }
            _ => ON_REF.contains(&command) && rest.first().is_some_and(|word| is_ref(word)),
        };
    if is_there {
        return Ok(());
    }
    if ON_REF.contains(&command) {
        bail!("{command} takes its ref right after it here: boite desktop {command} @ref ...");
    }
    let without = "without one it reaches the user's front app";
    bail!("{command} needs --app or --window-id naming an app this conversation started; {without}")
}

fn told(Listed { id, app_name, title, .. }: &Listed) -> String {
    let title = title.as_ref().filter(|title| !title.is_empty()).map(|title| format!(": {title}")).unwrap_or_default();
    format!("{id} ({}{title})", app_name.as_deref().unwrap_or("app"))
}

/// Such as `@s8f3k2p9:e1`.
fn is_ref(word: &str) -> bool {
    let parts = word.strip_prefix('@').and_then(|rest| rest.split_once(":e"));
    parts.is_some_and(|(snapshot, number)| {
        let is_made_of = |part: &str, fits: fn(&u8) -> bool| !part.is_empty() && part.as_bytes().iter().all(fits);
        is_made_of(snapshot, u8::is_ascii_alphanumeric) && is_made_of(number, u8::is_ascii_digit)
    })
}

fn only_own(app: &str, windows: &[Listed], own: &HashSet<u32>) -> Result<()> {
    let plain = |name: &str| name.to_lowercase().trim_end_matches(".app").to_string();
    let is_named = |window: &&Listed| window.app_name.as_ref().is_some_and(|name| plain(name) == plain(app));
    let (its, theirs): (Vec<_>, Vec<_>) = windows.iter().filter(is_named).partition(|window| own.contains(&window.pid));
    match (&its[..], &theirs[..]) {
        ([], _) => bail!("{app} is not one of this conversation's apps: start it with boite desktop run"),
        ([one, ..], [_, ..]) => bail!("the user runs {app} too: name the window with --window-id {}", one.id),
        _ => Ok(()),
    }
}

/// What `list-apps` or `list-windows` says, without the programs of the person.
pub fn only_its(output: String, own: &HashSet<u32>) -> String {
    let Ok(mut said) = serde_json::from_str::<Value>(&output) else { return output };
    let data = &mut said["data"];
    let list = if data.is_array() { Some(data) } else { data.get_mut("apps") };
    if let Some(list) = list.and_then(Value::as_array_mut) {
        let pid = |one: &Value| u32::try_from(one["pid"].as_u64()?).ok();
        list.retain(|one| pid(one).is_some_and(|pid| own.contains(&pid)));
    }
    format!("{said}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = r#"{"ok":true,"data":[
        {"id":"w-1","pid":10,"app_name":"TextEdit","title":"Notes"},
        {"id":"w-2","pid":20,"app_name":"TextEdit","title":"A letter of the person"},
        {"id":"w-3","pid":11,"app_name":"Preview"}
    ]}"#;

    #[test]
    fn a_command_reaches_only_what_the_conversation_started() {
        let own = HashSet::from([10, 11]);
        let why = |line: &str| {
            let words: Vec<_> = line.split(' ').map(String::from).collect();
            refuse(&words, &windows(WINDOWS), &own).err().map(|error| error.to_string()).unwrap_or_default()
        };
        for fine in [
            "snapshot --window-id w-1",
            "snapshot --app Preview",
            "set-value --app Preview -- --window-id w-2",
            "click @s8f3k2p9:e1",
            "wait 500",
            "list-windows",
            "wait --element @s8f3k2p9:e1 --predicate actionable --wait-timeout 5000",
            "snapshot --root @s8f3k2p9:e1 -i --compact",
            "wait --surface sheet --app Preview",
            "close-app Preview",
        ] {
            assert_eq!(why(fine), "", "{fine}");
        }
        let its =
            "window w-2 is not one of this conversation's apps; its windows: w-1 (TextEdit: Notes), w-3 (Preview)";
        assert_eq!(why("snapshot --window-id w-2"), its);
        let both = "the user runs textedit.app too: name the window with --window-id w-1";
        assert_eq!(why("snapshot --app textedit.app"), both);
        for (far, expected) in [
            ("snapshot --app Safari", "start it with boite desktop run"),
            ("close-app Safari", "start it with boite desktop run"),
            ("close-app TextEdit", "the user runs TextEdit too"),
            ("snapshot -i", "needs --app or --window-id"),
            ("snapshot --root e1 -i", "needs --app or --window-id"),
            // Only right after the command is it a ref.
            ("screenshot @s8f3k2p9:e1", "needs --app or --window-id"),
            ("click --timeout-ms 1 @s8f3k2p9:e1", "takes its ref right after it"),
            ("wait --element @s8f3k2p9:e1 --text Saved", "wait --text needs --app"),
            ("wait --element @s8f3k2p9:e1 --app Safari", "start it with boite desktop run"),
            ("wait --menu --window-id w-1", "wait --menu needs --app"),
            ("wait --element @s8f3k2p9:e1 --surface=sheet", "wait --surface needs --app"),
        ] {
            assert!(why(far).contains(expected), "{far}: {}", why(far));
        }
    }

    #[test]
    fn the_lists_have_only_what_the_conversation_started() {
        let own = HashSet::from([10, 11]);
        let only = |said: &str| only_its(said.into(), &own);
        assert!(!only(WINDOWS).contains("w-2") && only(WINDOWS).contains("w-3"));
        assert_eq!(only(r#"{"data":{"apps":[{"pid":20},{"pid":11}]}}"#), "{\"data\":{\"apps\":[{\"pid\":11}]}}\n");
        assert_eq!(only("not json\n"), "not json\n");
    }
}
