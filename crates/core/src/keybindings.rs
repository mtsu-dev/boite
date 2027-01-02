//! The keys a person chose for the commands of the clients.
//!
//! They are in a file of the data folder that has only what differs, for a person to edit as well: it is read whenever
//! somebody asks, and an edit reaches the clients at once. What it says that makes no sense is told, and left there.
//! The clients explain these errors by their words.

use crate::{
    App,
    disk::write_whole,
    error::{Error, Result, log, refuse},
    router::Routes,
    store::Tx,
    words,
};
use api::keybindings::{Get, Key, Keybindings, Keys, Reset, ResetParams, Set, SetParams};
use host::Changes;
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::{
    fs,
    io::{self, ErrorKind},
    path::PathBuf,
    thread,
    time::Duration,
};

const FILE: &str = "keybindings.json";
/// An editor saves in several steps.
const SETTLE: Duration = Duration::from_millis(100);

/// The one command that the wheel runs, and no key.
const WHEEL: &str = "zoom-wheel";
/// These have the keyboard only while a terminal has it.
const TERMINAL: &str = "terminal-";
const COMMANDS: &str = "new-thread palette sidebar panel browser changes files tasks close-surface settings \
    stash send-and-draft add-project pin rename retitle trace appearance providers pair theme-dark theme-light \
    theme-system archive import-session zoom-wheel terminal terminal-new terminal-split terminal-split-vertical \
    terminal-close terminal-find terminal-history terminal-previous-command terminal-next-command \
    terminal-next-tab terminal-previous-tab reopen-thread copy-answer find composer-model composer-effort \
    composer-mode composer-attach focus-composer region-next region-previous thread-previous thread-next \
    waiting-previous waiting-next project-previous project-next thread-1 thread-2 thread-3 thread-4 thread-5 \
    thread-6 thread-7 thread-8 thread-9";
/// The keys that have a name. Any other is one character, or `f1` to `f24`.
const NAMED: &str = "enter return escape esc tab space backspace delete del insert home end pageup pagedown up \
    down left right comma period slash backslash minus equal plus backquote bracketleft bracketright semicolon \
    quote";

/// What the clients were told last.
#[derive(Default)]
pub struct Told(Mutex<Option<Keybindings>>);

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, _| Ok(read(view.app)));
    routes.write::<Set>(set);
    routes.write::<Reset>(reset);
}

/// Follows the file for as long as the core runs.
pub fn start(app: &'static App) {
    let follow = move || -> io::Result<()> {
        let changes = Changes::of(&app.dir)?;
        loop {
            tell(app);
            changes.wait()?;
            thread::sleep(SETTLE);
        }
    };
    thread::spawn(move || follow().map_err(|error| log!("{FILE}: an edit shows once a client asks again: {error}")));
}

/// Tells the clients, if they were told something else.
fn tell(app: &App) {
    let mut told = app.keybindings.0.lock();
    let now = read(app);
    if told.as_ref() != Some(&now) {
        now.errors.iter().for_each(|error| log!("{error}"));
        app.hub.lock().emit(&now);
        *told = Some(now);
    }
}

fn place(app: &App) -> PathBuf {
    app.dir.join(FILE)
}

fn read(app: &App) -> Keybindings {
    let text = match fs::read_to_string(place(app)) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok("{}".into()),
        Err(error) => Err(format!("could not be read ({error})")),
    };
    let mut now = Keybindings { path: place(app).to_string_lossy().into(), bindings: [].into(), errors: vec![] };
    match text.and_then(|text| entries(&text)) {
        Ok(entries) => {
            for (command, wanted) in entries {
                match known(&command)
                    .map_err(|why| format!("{why} (the Keyboard settings list them)"))
                    .and_then(|()| keys(&command, &wanted).map_err(|why| format!("{command:?}: {why}")))
                {
                    Ok(keys) => drop(now.bindings.insert(command, keys)),
                    Err(why) => now.errors.push(format!("{FILE}: {why}")),
                }
            }
        }
        Err(why) => now.errors.push(format!("{FILE}: {why}")),
    }
    now
}

fn entries(text: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_str(text).map_err(|error| format!("not valid JSON ({error})"))? {
        Value::Object(entries) => Ok(entries),
        _ => Err(r#"expected an object of command ids to chords, like {"new-thread": "mod+shift+n"}"#.into()),
    }
}

fn known(command: &str) -> Result<(), String> {
    let is_known = COMMANDS.split(' ').any(|known| known == command);
    if is_known { Ok(()) } else { Err(format!("{:?} is not a command Boite has", words::cut(command, 100))) }
}

fn set(tx: &mut Tx, SetParams { command, chord }: SetParams) -> Result<Keybindings> {
    known(&command).map_err(|why| Error::Invalid(format!("command: {why}")))?;
    let keys = keys(&command, &chord).map_err(|why| Error::Invalid(format!("chord: {why}")))?;
    let keys = api::to_value(&keys)?;
    edit(tx, |entries| drop(entries.insert(command, keys)))
}

fn reset(tx: &mut Tx, ResetParams { command }: ResetParams) -> Result<Keybindings> {
    command.as_deref().map_or(Ok(()), known).map_err(|why| Error::Invalid(format!("command: {why}")))?;
    // What it does not know stays, for a newer Boite may.
    let goes = |name: &str| command.as_ref().map_or_else(|| known(name).is_ok(), |command| command == name);
    edit(tx, |entries| entries.retain(|name, _| !goes(name)))
}

/// Edits the file, one change after the other as every change is, and keeps what it says of anything else.
fn edit(tx: &mut Tx, change: impl FnOnce(&mut Map<String, Value>)) -> Result<Keybindings> {
    let file = place(tx.app);
    let mut entries = match fs::read_to_string(&file) {
        Ok(text) => match entries(&text) {
            Ok(entries) => entries,
            Err(why) => refuse!("{FILE}: {why}; fix it by hand at {} before changing a key here", file.display()),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => Map::new(),
        Err(error) => return Err(error.into()),
    };
    change(&mut entries);
    if !entries.is_empty() {
        write_whole(&file, format!("{}\n", serde_json::to_string_pretty(&entries)?))?;
    } else if file.exists() {
        fs::remove_file(&file)?;
    }
    tx.then(tell);
    Ok(read(tx.app))
}

/// What an entry gives a command, in as few words as it takes. `None` leaves it without a key.
fn keys(command: &str, wanted: &Value) -> Result<Option<Keys>, String> {
    let several = match wanted {
        Value::Null => return Ok(None),
        Value::String(text) => return chord(command, text).map(|chord| Some(Keys::One(chord))),
        Value::Array(several) => several,
        _ => return Err("expected a chord string like mod+shift+k, a list of chords, or null to unbind it".into()),
    };
    let mut keys = vec![];
    for (place, wanted) in several.iter().enumerate() {
        let at = format!("key {}", place + 1);
        let key = key(command, wanted, &at)?;
        if keys.contains(&key) {
            let (Key::Anywhere(chord) | Key::Somewhere { key: chord, .. }) = key;
            return Err(format!("{at} repeats {chord:?}"));
        }
        keys.push(key);
    }
    if command == WHEEL && keys.len() > 1 {
        return Err(format!("{command} takes one wheel chord, not {}", keys.len()));
    }
    Ok(match &keys[..] {
        [] => None,
        [Key::Anywhere(chord)] => Some(Keys::One(chord.clone())),
        _ => Some(Keys::Several(keys)),
    })
}

/// One of several, which may count in one place only.
fn key(command: &str, wanted: &Value, at: &str) -> Result<Key, String> {
    let (text, when) = match wanted {
        Value::Object(fields) => {
            if let Some(field) = fields.keys().find(|field| !["key", "when"].contains(&field.as_str())) {
                return Err(format!("{at} has {field:?}, which is not a field of a key (key, when)"));
            }
            (fields.get("key"), fields.get("when"))
        }
        text => (Some(text), None),
    };
    let Some(text) = text.and_then(Value::as_str) else {
        return Err(format!(
            r#"{at} must be a chord string like mod+shift+k, or {{"key": "mod+shift+k", "when": "terminal"}}"#
        ));
    };
    let key = chord(command, text).map_err(|why| format!("{at}: {why}"))?;
    let Some(when) = when else { return Ok(Key::Anywhere(key)) };
    let Some(when) = when.as_str().filter(|when| ["terminal", "outside-terminal"].contains(when)) else {
        return Err(format!(r#"{at} has "when": {when}, expected "terminal" or "outside-terminal""#));
    };
    let already = if command == WHEEL { "to the wheel" } else { "in a terminal" };
    if command == WHEEL || command.starts_with(TERMINAL) {
        return Err(format!(r#"{at} has "when", and {command} already applies {already} only"#));
    }
    Ok(Key::Somewhere { key, when: when.into() })
}

/// Checks a chord such as `mod+shift+k` or `alt+wheel`, for a command that takes it.
fn chord(command: &str, text: &str) -> Result<String, String> {
    let chord = text.trim().to_lowercase();
    let no = |why: &str| Err(format!("{text:?} {why}"));
    // `mod++` ends with the plus key.
    let written = chord.strip_suffix("++").map_or_else(|| chord.clone(), |held| format!("{held}+plus"));
    let mut parts: Vec<_> = written.split('+').map(str::trim).collect();
    let key = parts.pop().unwrap_or_default();
    let mut held = vec![];
    for part in parts {
        match modifier(part) {
            Some(modifier) if held.contains(&modifier) => return no(&format!("names {part} twice")),
            Some(modifier) => held.push(modifier),
            None => return no(&format!("has {part:?} where a modifier was expected (mod, ctrl, alt, shift, meta)")),
        }
    }
    let number =
        key.strip_prefix('f').and_then(|number| number.parse::<u8>().ok().filter(|_| !number.starts_with('0')));
    let is_function = number.is_some_and(|number| (1..=24).contains(&number));
    match key {
        "" => return no("names no key"),
        _ if modifier(key).is_some() => return no("ends on a modifier and names no key"),
        _ if key == "wheel"
            || is_function
            || NAMED.split(' ').any(|named| named == key)
            || key.chars().count() == 1 => {}
        _ => {
            return no(&format!(
                "has an unknown key {key:?} (a character, enter, escape, tab, space, up, down, left, right, home, end, \
                 pageup, pagedown, backspace, delete or f1 to f24)"
            ));
        }
    }
    // A bare letter is typing, and a bare wheel is scrolling. With Shift they still are.
    let is_free = held.iter().any(|modifier| *modifier != "shift");
    if key == "wheel" && !is_free {
        return no("has no modifier: the wheel needs mod, ctrl, alt or meta with it, or it only scrolls");
    }
    if !is_free && !is_function {
        return no("has no modifier: a chord needs mod, ctrl, alt or meta before its key");
    }
    // These are of the window, which would not let anybody have them.
    if is_free && !held.contains(&"alt") {
        if key == "q" && !held.contains(&"shift") {
            return no("is the desktop app's own quit key and cannot be given to a command");
        }
        if ["=", "equal", "+", "plus", "-", "minus", "_", "0"].contains(&key) {
            return no("is the desktop app's own zoom key and cannot be given to a command");
        }
    }
    match (command == WHEEL, key == "wheel") {
        (true, false) => {
            no(&format!("is a key, and {command} runs on the wheel: give it a chord ending on wheel, like mod+wheel"))
        }
        (false, true) => no(&format!("is the wheel, which only {WHEEL} takes: {command} needs a key")),
        _ => Ok(chord),
    }
}

fn modifier(word: &str) -> Option<&'static str> {
    Some(match word {
        "mod" => "mod",
        "ctrl" | "control" => "ctrl",
        "alt" | "option" => "alt",
        "shift" => "shift",
        "meta" | "cmd" | "command" | "win" => "meta",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_key_counts_when_it_fits_its_command() {
        // The command, what is asked for it, then what it gets or the start of why it does not.
        let cases = [
            ("palette", json!(" Mod+Shift+K "), Ok(json!("mod+shift+k"))),
            ("palette", json!("alt++"), Ok(json!("alt++"))),
            ("palette", json!("f5"), Ok(json!("f5"))),
            ("palette", json!(["mod+k"]), Ok(json!("mod+k"))),
            ("palette", json!([]), Ok(Value::Null)),
            ("palette", Value::Null, Ok(Value::Null)),
            (
                "palette",
                json!(["mod+k", { "key": "mod+j", "when": "terminal" }]),
                Ok(json!(["mod+k", { "key": "mod+j", "when": "terminal" }])),
            ),
            (WHEEL, json!("mod+wheel"), Ok(json!("mod+wheel"))),
            ("palette", json!("shift+k"), Err(r#""shift+k" has no modifier: a chord"#)),
            ("palette", json!("mod+mod+k"), Err(r#""mod+mod+k" names mod twice"#)),
            ("palette", json!("k+mod"), Err(r#""k+mod" has "k" where"#)),
            ("palette", json!("mod+"), Err(r#""mod+" names no key"#)),
            ("palette", json!("mod+f25"), Err(r#""mod+f25" has an unknown key "f25""#)),
            ("palette", json!("mod+q"), Err(r#""mod+q" is the desktop app's own quit"#)),
            ("palette", json!("mod+equal"), Err(r#""mod+equal" is the desktop app's own zoom"#)),
            ("palette", json!("mod+wheel"), Err(r#""mod+wheel" is the wheel, "#)),
            (WHEEL, json!("mod+k"), Err(r#""mod+k" is a key, and zoom-wheel"#)),
            ("palette", json!(["mod+k", "mod+k"]), Err(r#"key 2 repeats "mod+k""#)),
            ("palette", json!([{ "key": "mod+k", "when": "here" }]), Err(r#"key 1 has "when": "here", expected"#)),
            ("terminal-new", json!([{ "key": "mod+k", "when": "terminal" }]), Err(r#"key 1 has "when", and"#)),
            ("palette", json!(4), Err("expected a chord string")),
        ];
        for (command, wanted, expected) in cases {
            match (keys(command, &wanted), expected) {
                (Ok(keys), Ok(expected)) => assert_eq!(json!(keys), expected, "{wanted}"),
                (Err(why), Err(start)) => assert!(why.starts_with(start), "{wanted}: {why}"),
                (got, expected) => panic!("{wanted}: {got:?}, not {expected:?}"),
            }
        }
    }
}
