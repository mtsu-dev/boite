//! What `agent-desktop` may do in the session of the person: on a hidden desktop of Windows and among the programs of a
//! Mac, the keyboard, the mouse, the clipboard and the notices are theirs. A desktop on Linux has its own, and needs
//! none of this.

use anyhow::{Result, bail};
use api::desktop::Kind;

/// What is let through there: it reads a window, or acts in one without the keyboard and the mouse.
const FINE: &[&str] = &[
    "snapshot",
    "find",
    "get",
    "is",
    "screenshot",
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
    "wait",
    "list-apps",
    "list-windows",
    "list-surfaces",
    "list-displays",
    "close-app",
    "resize-window",
    "move-window",
    "minimize",
    "maximize",
    "restore",
    "status",
    "permissions",
    "session",
    "trace",
];
/// What is no single command on this desktop, on any system.
const NEVER: &[(&str, &str)] = &[
    ("mcp", "is a stdio server that waits for a client; run one boite desktop command at a time"),
    ("sandbox", "starts a machine of its own, outside this conversation's desktop"),
];
/// Why the others are not, and what does it instead.
const WHY: &[(&str, &str)] = &[
    ("type", "types with real keys; use set-value @ref \"text\""),
    ("press", "sends keys to the foreground app, which is the user's; click the menu item or button instead"),
    ("key-", "holds the user's keyboard"),
    ("focus-window", "brings a window over the user's"),
    ("focus", "takes the user's keyboard focus"),
    ("double-click", "moves the user's mouse"),
    ("triple-click", "moves the user's mouse"),
    ("hover", "moves the user's mouse"),
    ("drag", "moves the user's mouse"),
    ("mouse-", "moves the user's mouse"),
    ("clipboard-get", "reads the user's clipboard"),
    ("clipboard-", "changes the user's clipboard"),
    ("list-notifications", "reads the user's notifications"),
    ("dismiss-", "acts on the user's notifications"),
    ("notification-action", "acts on the user's notifications"),
    ("open-system-surface", "opens the user's taskbar, menus or Dock"),
    ("cursor-overlay", "draws over the user's screen"),
    ("launch", "starts an app Boite does not track; use boite desktop run"),
    ("batch", "runs commands Boite cannot check one by one; run them one at a time"),
];
/// Options that reach past the window of an app.
const TOO_FAR: &[(&str, &str)] = &[
    ("--headed", "drives the user's own keyboard and mouse"),
    ("--screen", "captures a whole display, the user's windows included; use --window-id"),
    ("--screenshot", "writes a capture Boite cannot aim at one window"),
    ("--debug", "writes a capture Boite cannot aim at one window"),
    ("--event", "watches every app and window of the session"),
    ("--notification", "reads the user's notifications"),
];
/// Those that say where a command goes. Only one of each is looked at.
const PLACES: &[&str] = &["--window-id", "--app", "--surface", "--root", "--element"];
/// The surfaces that belong to a window of an app.
const SURFACES: &[&str] = &["window", "focused", "menu", "sheet", "popover", "alert"];

/// The words before `--`: after it comes a text, never an option.
pub fn options(words: &[String]) -> &[String] {
    &words[..words.iter().position(|word| word == "--").unwrap_or(words.len())]
}

/// The values of an option, `None` for one that ends the command.
pub fn values<'a>(words: &'a [String], option: &str) -> Vec<Option<&'a str>> {
    let words = options(words);
    let value = |(at, word): (usize, &'a String)| match word.strip_prefix(option)? {
        "" => Some(words.get(at + 1).map(String::as_str)),
        rest => rest.strip_prefix('=').map(Some),
    };
    words.iter().enumerate().filter_map(value).collect()
}

pub fn has(words: &[String], option: &str) -> bool {
    !values(words, option).is_empty()
}

pub fn refuse(kind: Kind, words: &[String]) -> Result<()> {
    let command = words[0].as_str();
    if let Some((_, why)) = NEVER.iter().find(|(name, _)| *name == command) {
        bail!("{command} is refused: it {why}");
    }
    let place = match kind {
        Kind::Windows => "a hidden Windows desktop",
        Kind::Macos => "macOS, among the user's own apps",
        Kind::X11 | Kind::Session => return Ok(()),
    };
    let is_it = |name: &str| if name.ends_with('-') { command.starts_with(name) } else { command == name };
    let why = WHY.iter().find(|(name, _)| is_it(name)).map(|(_, why)| (command, *why));
    let too_far = || TOO_FAR.iter().copied().find(|(option, _)| has(words, option));
    if let Some((what, why)) = why.or_else(too_far) {
        bail!("{what} is refused on {place}: it {why}");
    }
    if !FINE.contains(&command) {
        bail!("{command} is not one boite desktop runs on {place}");
    }
    // It finds an app by its name, which that of the person has too.
    if command == "close-app" && (kind == Kind::Windows || has(words, "--force")) {
        let how = if kind == Kind::Windows { "" } else { " --force" };
        let instead = "boite desktop stop ends the conversation's apps";
        bail!("close-app{how} is refused on {place}: it can reach the user's copy of the app; {instead}");
    }
    if command == "permissions" && (has(words, "--request") || has(words, "--guide")) {
        let theirs = "open prompts and settings in the user's session, which are the user's to answer";
        bail!("permissions only reads here: --request and --guide {theirs}");
    }
    if let Some(twice) = PLACES.iter().find(|option| values(words, option).len() > 1) {
        bail!("{twice} is given more than once; give it once");
    }
    if let Some(surface) = values(words, "--surface").into_iter().flatten().find(|one| !SURFACES.contains(one)) {
        bail!("--surface {surface} is the user's, not an app's; use one of {}", SURFACES.join(", "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Kind, refuse};

    #[test]
    fn what_reaches_the_keyboard_or_the_screen_of_the_person_is_refused() {
        let why = |kind: Kind, line: &str| {
            let words: Vec<_> = line.split(' ').map(String::from).collect();
            refuse(kind, &words).err().map(|error| error.to_string()).unwrap_or_default()
        };
        for kind in [Kind::X11, Kind::Windows, Kind::Macos] {
            assert!(why(kind, "mcp").contains("mcp is refused: it is a stdio server"));
            assert!(why(kind, "sandbox start").contains("sandbox is refused: it starts a machine of its own"));
        }
        assert_eq!(why(Kind::X11, "press ctrl+c"), "");
        for fine in [
            "snapshot --window-id w-1 -i",
            "click @s1:e1",
            "set-value @s1:e1 -- --headed --app --app",
            "snapshot --surface=menu --app x",
            "wait 500",
            "permissions",
        ] {
            assert_eq!(why(Kind::Windows, fine) + &why(Kind::Macos, fine), "", "{fine}");
        }
        for (far, expected) in [
            ("click --headed @e1", "--headed is refused on a hidden Windows desktop"),
            ("press ctrl+s", "press is refused on a hidden Windows desktop"),
            ("mouse-wheel", "moves the user's mouse"),
            ("clipboard-get", "reads the user's clipboard"),
            ("launch notepad", "boite desktop run"),
            ("frobnicate", "is not one boite desktop runs"),
            ("find --surface taskbar", "the user's, not an app's"),
            ("wait --notification", "notifications"),
            ("screenshot --screen=1 @s1:e1", "--screen is refused"),
            ("permissions --request", "permissions only reads here"),
            ("close-app charmap", "close-app is refused"),
            ("snapshot --app a --app=b", "--app is given more than once"),
        ] {
            assert!(why(Kind::Windows, far).contains(expected), "{far}: {}", why(Kind::Windows, far));
        }
        assert!(why(Kind::Macos, "type @s1:e1 a").contains("type is refused on macOS, among the user's own apps"));
        assert!(why(Kind::Macos, "close-app --force Calculator").contains("close-app --force is refused"));
        assert_eq!(why(Kind::Macos, "close-app Calculator"), "");
    }
}
