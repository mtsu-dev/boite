//! What was typed after `boite browser`, as an action.

use anyhow::{Context, Result, bail};
use api::browser::{
    Action, Button, Click, ColorScheme, Decision, Direction, Look, Modifier, Orientation, Preset, Property, Shown, Wait,
};
use serde::de::{DeserializeOwned, IntoDeserializer, value::Error as Unknown};
use std::str::FromStr;

/// The commands whose last words are a text, taken as typed: an option comes before their target.
const TEXTS: [&str; 7] = ["fill", "type", "select", "eval", "evaluate", "dialog", "run"];

pub struct Asked {
    pub action: Action,
    pub tab: Option<String>,
    /// The file it writes.
    pub output: Option<String>,
    /// Without the page it leaves.
    pub quiet: bool,
}

/// Puts the options that every command of `boite` takes before the words of this one, which have options of their own.
pub fn sort(typed: Vec<String>) -> Vec<String> {
    if typed.first().is_none_or(|word| word != "browser") {
        return typed;
    }
    // Not known before the command itself, which options can precede.
    let mut is_text = None;
    let (mut ours, mut its, mut typed) = (vec![], vec![], typed.into_iter().skip(1));
    while let Some(word) = typed.next() {
        match word.as_str() {
            "--json" => ours.push(word),
            "--thread" | "--data-dir" => ours.extend([Some(word), typed.next()].into_iter().flatten()),
            "--tab" => its.extend([Some(word), typed.next()].into_iter().flatten()),
            // From its target on, a text is a text.
            _ if is_text == Some(true) && !word.starts_with('-') => {
                its.push(word);
                break;
            }
            _ => {
                if !word.starts_with('-') {
                    is_text.get_or_insert(TEXTS.contains(&word.as_str()));
                }
                its.push(word);
            }
        }
    }
    ["browser".into()].into_iter().chain(ours).chain(["--".into()]).chain(its).chain(typed).collect()
}

/// Words that are taken one after the other.
pub struct Words {
    command: String,
    rest: Vec<String>,
}

impl Words {
    pub fn new(command: &str, rest: &[String]) -> Self {
        Self { command: command.into(), rest: rest.to_vec() }
    }

    pub fn left(self) -> Vec<String> {
        self.rest
    }

    /// Whether an option is there. It is taken out.
    fn has(&mut self, names: &[&str]) -> bool {
        let before = self.rest.len();
        self.rest.retain(|word| !names.contains(&word.as_str()));
        self.rest.len() < before
    }

    fn option(&mut self, names: &[&str]) -> Result<Option<String>> {
        let Some(at) = self.rest.iter().position(|word| names.contains(&word.as_str())) else { return Ok(None) };
        if at + 1 >= self.rest.len() {
            bail!("browser {} {} needs a value", self.command, self.rest[at]);
        }
        let value = self.rest.remove(at + 1);
        self.rest.remove(at);
        Ok(Some(value))
    }

    fn number<T: FromStr>(&mut self, names: &[&str]) -> Result<Option<T>> {
        let given = self.option(names)?;
        given
            .map(|text| text.parse().ok().with_context(|| format!("{} takes a whole number, not {text}", names[0])))
            .transpose()
    }

    fn next(&mut self) -> Option<String> {
        (!self.rest.is_empty()).then(|| self.rest.remove(0))
    }

    pub fn need(&mut self, what: &str) -> Result<String> {
        let word = self.next().filter(|word| !word.is_empty());
        word.with_context(|| format!("browser {} needs {what}; boite browser help lists the commands", self.command))
    }

    /// One of the words the contract knows.
    fn one<T: DeserializeOwned>(&mut self, what: &str) -> Result<T> {
        let word = self.need(what)?;
        one(&word).with_context(|| format!("browser {} takes {what}, not {word}", self.command))
    }

    /// All that is left, as one text.
    fn text(&mut self) -> Option<String> {
        (!self.rest.is_empty()).then(|| std::mem::take(&mut self.rest).join(" "))
    }
}

fn one<T: DeserializeOwned>(word: &str) -> Option<T> {
    T::deserialize(IntoDeserializer::<Unknown>::into_deserializer(word)).ok()
}

pub fn read(typed: &[String]) -> Result<Asked> {
    let (command, rest) = typed.split_first().map_or(("status", typed), |(command, rest)| (command.as_str(), rest));
    let mut words = Words::new(command, rest);
    let mut tab = words.tab()?;
    let quiet = if TEXTS.contains(&words.command.as_str()) {
        words.rest.first().is_some_and(|word| word == "-q" || word == "--quiet") && words.next().is_some()
    } else {
        words.has(&["-q", "--quiet"])
    };
    let mut output = None;
    let action = match words.command.as_str() {
        "tab" => {
            let (action, named) = tab_command(&mut words)?;
            tab = named.or(tab);
            action
        }
        "screenshot" => {
            output = words.option(&["--output"])?.or_else(|| words.next());
            Action::Screenshot
        }
        "download" => {
            let action = download(&mut words)?;
            if matches!(action, Action::DownloadRead { .. }) {
                output = words.next();
            }
            action
        }
        _ => action(&mut words)?,
    };
    if let Some(word) = words.next() {
        bail!("browser {} does not take {word:?}; boite browser help lists the commands", words.command);
    }
    Ok(Asked { action, tab, output, quiet })
}

impl Words {
    /// The tab it is about. In a command that ends with a text, it comes before the target.
    pub fn tab(&mut self) -> Result<Option<String>> {
        if !TEXTS.contains(&self.command.as_str()) {
            return self.option(&["--tab"]);
        }
        let options = self.rest.iter().position(|word| !word.starts_with('-')).unwrap_or(self.rest.len());
        let before = self.rest[..options].iter().any(|word| word == "--tab");
        if before { self.option(&["--tab"]) } else { Ok(None) }
    }
}

fn action(words: &mut Words) -> Result<Action> {
    let command = words.command.clone();
    Ok(match command.as_str() {
        "status" => Action::Status,
        "profiles" if words.rest.first().is_some_and(|word| word == "add") => {
            words.next();
            Action::ProfileAdd { name: words.text().context("browser profiles add needs a name")? }
        }
        "profiles" => Action::Profiles,
        "show" => Action::Show,
        "close" => Action::Close { manual: false },
        "open" => Action::Open { profile: words.option(&["--profile"])?, url: words.need("a url")?, reuse: true },
        "goto" | "navigate" => Action::Navigate { url: words.need("a url")? },
        "back" => Action::History { direction: Direction::Back },
        "forward" => Action::History { direction: Direction::Forward },
        "reload" => Action::History { direction: Direction::Reload },
        "snapshot" => Action::Snapshot(Look {
            interactive: words.has(&["-i", "--interactive"]),
            compact: words.has(&["-c", "--compact"]),
            urls: words.has(&["-u", "--urls"]),
            view: Some(if words.has(&["--full"]) { Shown::Full } else { Shown::Diff }),
            depth: words.number(&["-d", "--depth"])?,
            selector: words.option(&["-s", "--selector"])?,
            max_chars: None,
        }),
        "click" | "dblclick" => click(words)?,
        "hover" => Action::Hover { selector: words.need("a target")? },
        "focus" => Action::Focus { selector: words.need("a target")? },
        "scrollintoview" => Action::Scrollintoview { selector: words.need("a target")? },
        "check" => Action::Check { force: words.has(&["--force"]), selector: words.need("a target")? },
        "uncheck" => Action::Uncheck { force: words.has(&["--force"]), selector: words.need("a target")? },
        "fill" => {
            Action::Fill { selector: words.need("a target")?, text: words.text().context("browser fill needs a text")? }
        }
        "type" => {
            Action::Type { selector: words.need("a target")?, text: words.text().context("browser type needs a text")? }
        }
        "select" => {
            let selector = words.need("a target")?;
            let first = words.need("a value")?;
            Action::Select { selector, values: [first].into_iter().chain(words.rest.drain(..)).collect() }
        }
        "press" | "key" => Action::Press { key: words.need("a key")? },
        "scroll" => scroll(words)?,
        "wait" => wait(words)?,
        "get" => {
            let what: Property = words.one("text, html, value, attr, title, url, count or box")?;
            let selector = words.next();
            Action::Get { what, selector, name: if what == Property::Attr { words.next() } else { None } }
        }
        "is" => match words.one("visible, enabled or checked")? {
            what @ (Property::Visible | Property::Enabled | Property::Checked) => {
                Action::Get { what, selector: Some(words.need("a target")?), name: None }
            }
            _ => bail!("browser is takes visible, enabled or checked"),
        },
        "eval" | "evaluate" => Action::Evaluate { expression: words.text().context("browser eval needs JavaScript")? },
        "dialog" => {
            let decision =
                if words.rest.is_empty() { Decision::Status } else { words.one("accept, dismiss or status")? };
            Action::Dialog { decision, text: words.text() }
        }
        "set" => match words.need("viewport or media")?.as_str() {
            "viewport" => resize(words)?,
            "media" => Action::Appearance { color_scheme: words.one::<ColorScheme>("light, dark or system")? },
            _ => bail!("browser set takes viewport <width> <height> or media light|dark|system"),
        },
        "resize" => resize(words)?,
        "reset-viewport" => Action::ResetViewport,
        "preset" => {
            let preset: Preset = words.one("iphone-se, iphone-15-pro, pixel-8, galaxy-s24, ipad-mini, ipad-pro-11, laptop-1366x768 or desktop-1920x1080")?;
            let orientation =
                if words.rest.is_empty() { None } else { Some(words.one::<Orientation>("portrait or landscape")?) };
            Action::Preset { preset, orientation }
        }
        "diagnostics" => Action::Diagnostics { clear: words.has(&["--clear"]) },
        "network" => {
            let filter = words.option(&["--filter"])?;
            match words.next() {
                None => Action::Network { filter },
                Some(word) if word == "stop" => Action::NetworkStop,
                Some(call_id) => Action::NetworkDetail { call_id },
            }
        }
        "downloads" => Action::Downloads,
        _ => bail!("unknown browser command {command:?}; boite browser help lists the commands"),
    })
}

fn tab_command(words: &mut Words) -> Result<(Action, Option<String>)> {
    Ok(match words.next().as_deref() {
        None | Some("list") => (Action::Status, None),
        Some("new") => {
            words.command = "tab new".into();
            (Action::Open { profile: words.option(&["--profile"])?, url: words.need("a url")?, reuse: false }, None)
        }
        Some("close") => (Action::Close { manual: false }, words.next()),
        Some(tab) => (Action::Activate, Some(tab.into())),
    })
}

fn click(words: &mut Words) -> Result<Action> {
    let named = |name: &str| {
        one::<Button>(name).with_context(|| format!("--button takes left, right, middle, back or forward, not {name}"))
    };
    let held = |name: &str| match name.trim().to_lowercase().as_str() {
        "alt" => Ok(Modifier::Alt),
        "control" | "ctrl" => Ok(Modifier::Control),
        "meta" | "cmd" | "command" => Ok(Modifier::Meta),
        "shift" => Ok(Modifier::Shift),
        _ => bail!("--modifiers takes alt, control, meta or shift, joined by a comma, not {name}"),
    };
    let modifiers = words.option(&["--modifiers"])?;
    Ok(Action::Click(Click {
        count: (words.command == "dblclick").then_some(2),
        force: words.has(&["--force"]),
        button: words.option(&["--button"])?.map(|name| named(&name)).transpose()?,
        modifiers: modifiers.iter().flat_map(|all| all.split([',', '+'])).map(held).collect::<Result<_>>()?,
        selector: words.need("a target")?,
    }))
}

fn scroll(words: &mut Words) -> Result<Action> {
    let selector = words.option(&["--selector"])?;
    let way = words.need("up, down, left or right")?;
    let far = words.next().map_or(Ok(300.0), |far| far.parse().with_context(|| format!("{far:?} is no distance")))?;
    let (x, y) = match way.as_str() {
        "up" => (0.0, -far),
        "down" => (0.0, far),
        "left" => (-far, 0.0),
        "right" => (far, 0.0),
        _ => bail!("browser scroll takes up, down, left or right, not {way}"),
    };
    Ok(Action::Scroll { x, y, selector })
}

fn wait(words: &mut Words) -> Result<Action> {
    let mut wait = Wait {
        timeout_ms: words.number(&["--timeout"])?,
        text: words.option(&["--text"])?,
        url: words.option(&["--url"])?,
        r#fn: words.option(&["--fn"])?,
        load: words
            .option(&["--load"])?
            .map(|load| one(&load).context("--load takes load, domcontentloaded or networkidle"))
            .transpose()?,
        ..Wait::default()
    };
    let target = words.next();
    wait.ms = target.as_ref().and_then(|target| target.parse().ok());
    wait.selector = target.filter(|_| wait.ms.is_none());
    let conditions = [
        wait.ms.is_some(),
        wait.selector.is_some(),
        wait.text.is_some(),
        wait.url.is_some(),
        wait.r#fn.is_some(),
        wait.load.is_some(),
    ];
    if conditions.into_iter().filter(|given| *given).count() != 1 {
        bail!("browser wait takes one of a target, a number of milliseconds, --text, --url, --fn or --load");
    }
    Ok(Action::Wait(wait))
}

fn resize(words: &mut Words) -> Result<Action> {
    let mut side = |what: &str| -> Result<u32> {
        words.need(what)?.parse().with_context(|| format!("{what} is a number of pixels"))
    };
    Ok(Action::Resize { width: side("a width")?, height: side("a height")? })
}

fn download(words: &mut Words) -> Result<Action> {
    let what = words.need("save, wait or discard")?;
    let timeout_ms = words.number(&["--timeout"])?;
    let download_id = words.need("the id of a download")?;
    Ok(match what.as_str() {
        "save" => Action::DownloadRead { download_id, offset: 0, max_bytes: None },
        "wait" => Action::DownloadWait { download_id, timeout_ms },
        "discard" => Action::DownloadDiscard { download_id },
        _ => bail!("browser download takes save <id> [path], wait <id> [--timeout <ms>] or discard <id>"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn typed(line: &str) -> Vec<String> {
        line.split(' ').map(Into::into).collect()
    }

    #[test]
    fn a_line_is_read_as_an_action() {
        for (line, action) in [
            (
                "open http://a.b --profile work",
                json!({ "kind": "open", "url": "http://a.b", "profile": "work", "reuse": true }),
            ),
            (
                "click --button right --modifiers ctrl,shift @e3",
                json!({ "kind": "click", "selector": "@e3", "button": "right", "modifiers": ["control", "shift"] }),
            ),
            ("fill @e2 --tab is -q text", json!({ "kind": "fill", "selector": "@e2", "text": "--tab is -q text" })),
            ("select #s a b", json!({ "kind": "select", "selector": "#s", "values": ["a", "b"] })),
            ("wait 200", json!({ "kind": "wait", "ms": 200 })),
            ("wait --url **/in --timeout 500", json!({ "kind": "wait", "url": "**/in", "timeoutMs": 500 })),
            ("scroll up 40", json!({ "kind": "scroll", "x": 0.0, "y": -40.0 })),
            ("snapshot -i -d 3", json!({ "kind": "snapshot", "interactive": true, "depth": 3, "view": "diff" })),
            ("tab new http://a.b", json!({ "kind": "open", "url": "http://a.b" })),
            ("network n3", json!({ "kind": "network-detail", "callId": "n3" })),
            ("preset pixel-8 landscape", json!({ "kind": "preset", "preset": "pixel-8", "orientation": "landscape" })),
        ] {
            assert_eq!(json!(read(&typed(line)).unwrap().action), action, "{line}");
        }
        for line in
            ["open", "click", "fill @e2", "wait", "wait 3 --text x", "scroll far", "is text @e1", "fly", "close now"]
        {
            assert!(read(&typed(line)).is_err(), "{line}");
        }
        let asked = read(&typed("fill --tab browser:x -q @e2 a")).unwrap();
        assert_eq!((asked.tab.as_deref(), asked.quiet), (Some("browser:x"), true));
    }

    #[test]
    fn the_options_of_every_command_come_first() {
        let sorted = |line: &str| sort(typed(line)).join(" ");
        assert_eq!(sorted("browser get text @e1 --json"), "browser --json -- get text @e1");
        assert_eq!(sorted("browser fill --json @e1 --json"), "browser --json -- fill @e1 --json");
        assert_eq!(sorted("browser --thread t fill @e1 a --json"), "browser --thread t -- fill @e1 a --json");
        assert_eq!(sorted("browser run --tab browser:x a.js --json"), "browser -- run --tab browser:x a.js --json");
        assert_eq!(sorted("ask --json x"), "ask --json x");
    }
}
