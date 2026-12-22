//! What `agent-desktop` may do on a hidden desktop of the person's own session: the keyboard, the mouse, the clipboard
//! and the notices are theirs there. A desktop on Linux has its own, and needs none of this.

use anyhow::{Result, bail};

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
/// Why the others are not, where a word helps.
const WHY: &[(&str, &str)] = &[
    ("type", "types with the keys of the user; use set-value @ref \"text\""),
    ("press", "sends keys to the program in front, which is the user's; click the menu item or the button"),
    ("launch", "starts an app Boite does not follow; use boite desktop run"),
    ("batch", "runs commands Boite cannot check one by one; run them one at a time"),
    ("close-app", "finds an app by its name, which can be the user's; use boite desktop stop"),
];
/// Options that reach past the window of an app.
const TOO_FAR: &[&str] =
    &["--headed", "--screen", "--screenshot", "--debug", "--event", "--notification", "--request", "--guide"];
/// The surfaces that belong to a window of an app.
const SURFACES: &[&str] = &["window", "focused", "menu", "sheet", "popover", "alert"];

/// What is no single command on this desktop, on any system.
pub fn refuse_always(words: &[String]) -> Result<()> {
    match words[0].as_str() {
        "mcp" => bail!("desktop mcp is a server that waits for a client; run one boite desktop command at a time"),
        "sandbox" => bail!("desktop sandbox starts a machine of its own, outside the desktop of this conversation"),
        _ => Ok(()),
    }
}

pub fn refuse(words: &[String]) -> Result<()> {
    let command = words[0].as_str();
    if !FINE.contains(&command) {
        let why = WHY.iter().find(|(name, _)| *name == command).map(|(_, why)| *why);
        bail!("desktop {command} {}", why.unwrap_or("reaches the keyboard, the mouse or the session of the user"));
    }
    let mut options = words.iter().take_while(|word| *word != "--").peekable();
    while let Some(word) = options.next() {
        let (name, value) = word.split_once('=').map_or((word.as_str(), None), |(name, value)| (name, Some(value)));
        if TOO_FAR.contains(&name) {
            bail!("desktop {command} {name} reaches past the window of an app, which is the user's here");
        }
        let surface = value.or_else(|| options.peek().map(|next| next.as_str())).unwrap_or_default();
        if name == "--surface" && !SURFACES.contains(&surface) {
            bail!("desktop {command} --surface {surface} is the user's here; an app has {}", SURFACES.join(", "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::refuse;

    #[test]
    fn what_reaches_the_keyboard_or_the_screen_of_the_person_is_refused() {
        let refused = |line: &str| refuse(&line.split(' ').map(String::from).collect::<Vec<_>>()).is_err();
        for fine in ["snapshot --app Paint -i", "click @e1", "set-value @e1 -- --headed", "find --surface menu"] {
            assert!(!refused(fine), "{fine}");
        }
        let far =
            ["press ctrl+s", "click --headed @e1", "screenshot --screen=1", "find --surface taskbar", "clipboard-get"];
        for far in far {
            assert!(refused(far), "{far}");
        }
    }
}
