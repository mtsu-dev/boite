//! What was typed after `boite browser`, as an action.

use super::words::{Words, ends_with_text, one};
use anyhow::{Context, Result, bail};
use api::browser::{
    Action, Click, Codec, ColorScheme, Decision, Direction, Look, Modifier, Orientation, Preset, Property, Shown, Wait,
};
use serde_json::json;

const SCREENS: &str =
    "iphone-se, iphone-15-pro, pixel-8, galaxy-s24, ipad-mini, ipad-pro-11, laptop-1366x768, desktop-1920x1080";
const BUTTONS: &str = "left, right, middle, back, forward";

pub struct Asked {
    pub action: Action,
    pub tab: Option<String>,
    /// The script whose step it is.
    pub script: Option<String>,
    /// The file it writes.
    pub output: Option<String>,
    /// Without the page it leaves.
    pub quiet: bool,
}

pub fn read(typed: &[String]) -> Result<Asked> {
    let (command, rest) = typed.split_first().map_or(("status", typed), |(command, rest)| (command.as_str(), rest));
    let mut words = Words::new(command, rest);
    let mut tab = words.option(&["--tab"])?;
    let quiet = if ends_with_text(command) {
        words.rest.first().is_some_and(|word| word == "-q" || word == "--quiet") && words.next().is_some()
    } else {
        words.has(&["-q", "--quiet"])
    };
    // A tab was once named by the last word alone.
    let is_tab = |word: &String| {
        let id = word.strip_prefix("browser:").unwrap_or_default();
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    };
    if tab.is_none() && command != "tab" {
        tab = words.rest.iter().rposition(is_tab).map(|at| words.rest.remove(at));
    }
    let mut output = None;
    let action = match command {
        "tab" => {
            let (action, named) = tab_command(&mut words)?;
            tab = named.or(tab);
            action
        }
        "screenshot" => {
            output = words.option(&["--output"])?;
            if output.is_none() && words.rest.first().is_some_and(|word| !word.starts_with('-')) {
                output = words.next();
            }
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
    words.none()?;
    // The core would say the same, a call later.
    if let Some(problem) = boite_core::browser_refusal(&action) {
        bail!(problem);
    }
    Ok(Asked { action, tab, script: None, output, quiet })
}

fn action(words: &mut Words) -> Result<Action> {
    let command = words.command.clone();
    Ok(match command.as_str() {
        "status" => Action::Status,
        "profiles" => profiles(words)?,
        "show" => Action::Show,
        "close" => Action::Close { manual: false },
        "open" => {
            let profile = words.option(&["--profile"])?;
            Action::Open { profile, url: words.need("a url")?, reuse: true, manual: false }
        }
        "goto" | "navigate" => Action::Navigate { url: words.need("a url")? },
        "back" => Action::History { direction: Direction::Back },
        "forward" => Action::History { direction: Direction::Forward },
        "reload" => Action::History { direction: Direction::Reload },
        "click" | "dblclick" => click(words)?,
        "hover" => Action::Hover { selector: words.need("a target")? },
        "focus" => Action::Focus { selector: words.need("a target")? },
        "scrollintoview" => Action::Scrollintoview { selector: words.need("a target")? },
        "check" => Action::Check { force: words.has(&["--force"]), selector: words.need("a target")? },
        "uncheck" => Action::Uncheck { force: words.has(&["--force"]), selector: words.need("a target")? },
        "fill" | "type" | "select" => typed(words)?,
        "press" | "key" => Action::Press { key: words.need("a key")? },
        "scroll" => scroll(words)?,
        "wait" => wait(words)?,
        "dialog" => {
            let decision = words.next().unwrap_or_else(|| "status".into());
            let decision =
                one::<Decision>(&decision).context("browser dialog takes accept [text], dismiss or status")?;
            Action::Dialog { decision, text: words.text() }
        }
        "snapshot" | "get" | "is" | "eval" | "evaluate" | "diagnostics" | "diagnostics-clear" | "network" => {
            reading(words)?
        }
        "set" => match words.next().as_deref() {
            Some("viewport") => resize(words)?,
            Some("media") => Action::Appearance { color_scheme: words.one::<ColorScheme>("light, dark or system")? },
            _ => bail!("browser set takes viewport <width> <height> or media light|dark|system"),
        },
        "resize" => resize(words)?,
        "appearance" => Action::Appearance { color_scheme: words.one::<ColorScheme>("light, dark or system")? },
        "reset-viewport" => Action::ResetViewport,
        "preset" => {
            let preset = one::<Preset>(&words.need("a preset name")?);
            let preset = preset.with_context(|| format!("Available presets: {SCREENS}"))?;
            let orientation = words.rest.first().and_then(|word| one::<Orientation>(word));
            if orientation.is_some() {
                words.next();
            }
            Action::Preset { preset, orientation }
        }
        "downloads" => Action::Downloads,
        "recording-start" => {
            let (rate, codec) = (words.number(&["--fps"])?, words.option(&["--codec"])?);
            let codec = codec.map(|codec| one::<Codec>(&codec.to_lowercase()));
            Action::RecordingStart {
                indicators: None,
                frame_rate: rate,
                codec: codec.map(|codec| codec.context("recording codec must be h264, hevc, av1")).transpose()?,
            }
        }
        "recording-stop" => Action::RecordingStop,
        _ => bail!("unknown browser command {command:?}; boite browser help lists the commands"),
    })
}

fn profiles(words: &mut Words) -> Result<Action> {
    Ok(match words.next().as_deref() {
        None => Action::Profiles,
        Some("add") => Action::ProfileAdd { name: words.text().context("browser profiles add needs a profile name")? },
        Some(other) => bail!("browser profiles does not take {other:?}; boite browser help lists the commands"),
    })
}

/// What an agent types in a page.
fn typed(words: &mut Words) -> Result<Action> {
    let selector = words.need("a target")?;
    if words.command == "select" {
        let first = words.need("a value")?;
        return Ok(Action::Select { selector, values: [first].into_iter().chain(words.rest.drain(..)).collect() });
    }
    let command = words.command.clone();
    let text = words.text().with_context(|| format!("browser {command} needs a target and its text"))?;
    Ok(if command == "fill" { Action::Fill { selector, text } } else { Action::Type { selector, text } })
}

/// What an agent reads of a page.
fn reading(words: &mut Words) -> Result<Action> {
    Ok(match words.command.as_str() {
        "snapshot" => Action::Snapshot(Look {
            interactive: words.has(&["-i", "--interactive"]),
            compact: words.has(&["-c", "--compact"]),
            urls: words.has(&["-u", "--urls"]),
            view: Some(if words.has(&["--full"]) { Shown::Full } else { Shown::Diff }),
            depth: words.number(&["-d", "--depth"])?,
            selector: words.option(&["-s", "--selector"])?,
            max_chars: None,
        }),
        "get" => {
            let what: Property = words.one("text, html, value, attr, title, url, count or box")?;
            let selector = words.next();
            Action::Get { what, selector, name: if what == Property::Attr { words.next() } else { None } }
        }
        "is" => match one(&words.need("visible, enabled or checked")?) {
            Some(what @ (Property::Visible | Property::Enabled | Property::Checked)) => {
                Action::Get { what, selector: Some(words.need("a target")?), name: None }
            }
            _ => bail!("browser is takes visible, enabled or checked"),
        },
        "diagnostics" => Action::Diagnostics { clear: words.has(&["--clear"]) },
        "diagnostics-clear" => Action::Diagnostics { clear: true },
        "network" => {
            let filter = words.option(&["--filter"])?;
            match words.next() {
                None => Action::Network { filter },
                Some(_) if filter.is_some() => {
                    bail!("browser network --filter goes with the list, not with one call")
                }
                Some(word) if word == "stop" => Action::NetworkStop,
                Some(call_id) => Action::NetworkDetail { call_id },
            }
        }
        _ => Action::Evaluate { expression: words.text().context("browser eval needs a JavaScript expression")? },
    })
}

fn tab_command(words: &mut Words) -> Result<(Action, Option<String>)> {
    Ok(match words.next().as_deref() {
        None | Some("list") => (Action::Status, None),
        Some("new") => {
            words.command = "tab new".into();
            let profile = words.option(&["--profile"])?;
            (Action::Open { profile, url: words.need("a url")?, reuse: false, manual: false }, None)
        }
        Some("close") => (Action::Close { manual: false }, words.next()),
        Some(tab) => (Action::Activate, Some(tab.into())),
    })
}

fn click(words: &mut Words) -> Result<Action> {
    let command = words.command.clone();
    let held = |name: &str| {
        let name = name.trim();
        Ok(match name.to_lowercase().as_str() {
            "alt" => Modifier::Alt,
            "control" | "ctrl" => Modifier::Control,
            "meta" | "cmd" | "command" => Modifier::Meta,
            "shift" => Modifier::Shift,
            _ => bail!(
                "browser {command} --modifiers: unknown modifier {}; use alt, control, meta or shift, joined by a comma",
                json!(name)
            ),
        })
    };
    let force = words.has(&["--force"]);
    let button = words.option(&["--button"])?.map(|name| one(&name.to_lowercase()));
    let button = button.map(|button| button.with_context(|| format!("browser {command} --button takes {BUTTONS}")));
    let given = words.option(&["--modifiers"])?;
    let given = given.iter().flat_map(|all| all.split([',', '+'])).map(held).collect::<Result<Vec<_>>>()?;
    // Each once, in one order.
    let all = [Modifier::Alt, Modifier::Control, Modifier::Meta, Modifier::Shift];
    Ok(Action::Click(Click {
        count: (command == "dblclick").then_some(2),
        force,
        button: button.transpose()?.filter(|button| *button != api::browser::Button::Left),
        modifiers: all.into_iter().filter(|key| given.contains(key)).collect(),
        selector: words.need("a target")?,
    }))
}

fn scroll(words: &mut Words) -> Result<Action> {
    let selector = words.option(&["--selector"])?;
    let way = words.need("up, down, left or right")?;
    let (x, y) = match way.as_str() {
        "up" => (0.0, -1.0),
        "down" => (0.0, 1.0),
        "left" => (-1.0, 0.0),
        "right" => (1.0, 0.0),
        x => {
            // Two distances, as it was first typed.
            let x = x.parse().ok().with_context(|| format!("browser scroll takes up, down, left or right, not {x}"))?;
            let y = words.need("a y distance")?;
            return Ok(Action::Scroll {
                x,
                y: y.parse().ok().with_context(|| format!("{y:?} is no distance"))?,
                selector,
            });
        }
    };
    let far = words.next().map_or(Ok(300), |far| words.whole::<i32>("distance", &far))?;
    Ok(Action::Scroll { x: x * f64::from(far), y: y * f64::from(far), selector })
}

fn wait(words: &mut Words) -> Result<Action> {
    let mut wait = Wait {
        timeout_ms: words.number(&["--timeout"])?,
        text: words.option(&["--text"])?,
        url: words.option(&["--url"])?,
        r#fn: words.option(&["--fn"])?,
        load: words
            .option(&["--load"])?
            .map(|load| one(&load).context("browser wait --load takes domcontentloaded, load or networkidle"))
            .transpose()?,
        ..Wait::default()
    };
    let target = words.next();
    let is_alone = [&wait.text, &wait.url, &wait.r#fn].iter().all(|given| given.is_none()) && wait.load.is_none();
    wait.ms = target.as_ref().filter(|_| is_alone).and_then(|target| target.parse().ok());
    if wait.ms.is_some() {
        wait.timeout_ms = None;
    }
    wait.selector = target.filter(|_| wait.ms.is_none());
    Ok(Action::Wait(wait))
}

fn resize(words: &mut Words) -> Result<Action> {
    let mut side = |what: &str| -> Result<u32> {
        let sides = "browser dimensions must be integers between 240 and 3840";
        words.need(what)?.parse().ok().context(sides)
    };
    Ok(Action::Resize { width: side("a width")?, height: side("a height")? })
}

fn download(words: &mut Words) -> Result<Action> {
    let what = words.need("save, wait or discard")?;
    if !["save", "wait", "discard"].contains(&what.as_str()) {
        bail!("browser download takes save <id> [path], wait <id> [--timeout <ms>] or discard <id>");
    }
    let timeout_ms = if what == "wait" { words.number(&["--timeout"])? } else { None };
    let download_id = words.need("a download id from browser downloads")?;
    Ok(match what.as_str() {
        "save" => Action::DownloadRead { download_id, offset: 0, max_bytes: None },
        "wait" => Action::DownloadWait { download_id, timeout_ms },
        _ => Action::DownloadDiscard { download_id },
    })
}

#[cfg(test)]
mod tests {
    use super::read;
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
                "click --button Right --modifiers Shift,ctrl+cmd @e3",
                json!({ "kind": "click", "selector": "@e3", "button": "right", "modifiers": ["control", "meta", "shift"] }),
            ),
            ("click @e3 --button left", json!({ "kind": "click", "selector": "@e3" })),
            ("fill @e2 say -q", json!({ "kind": "fill", "selector": "@e2", "text": "say -q" })),
            ("select #s a b", json!({ "kind": "select", "selector": "#s", "values": ["a", "b"] })),
            ("wait 200", json!({ "kind": "wait", "ms": 200 })),
            ("wait --url **/in --timeout 500", json!({ "kind": "wait", "url": "**/in", "timeoutMs": 500 })),
            ("scroll up 40", json!({ "kind": "scroll", "x": 0.0, "y": -40.0 })),
            ("scroll 0 -200", json!({ "kind": "scroll", "x": 0.0, "y": -200.0 })),
            ("snapshot -i -d 3", json!({ "kind": "snapshot", "interactive": true, "depth": 3, "view": "diff" })),
            ("tab new http://a.b", json!({ "kind": "open", "url": "http://a.b" })),
            ("network n3", json!({ "kind": "network-detail", "callId": "n3" })),
            ("preset pixel-8 landscape", json!({ "kind": "preset", "preset": "pixel-8", "orientation": "landscape" })),
            (
                "recording-start --fps 60 --codec AV1",
                json!({ "kind": "recording-start", "frameRate": 60, "codec": "av1" }),
            ),
        ] {
            assert_eq!(json!(read(&typed(line)).unwrap().action), action, "{line}");
        }
        for (line, why) in [
            ("click", "needs a target"),
            ("click @e2 --button side", "browser click --button takes left, right, middle, back, forward"),
            ("click @e2 --modifiers shift,", "unknown modifier \"\""),
            ("click @e2 --button", "--button needs a value"),
            ("click @e2 --bogus", "does not take \"--bogus\""),
            ("press Hyper+q", "unsupported browser key"),
            ("wait --text a --url b", "exactly one condition"),
            ("network n4 --filter x", "goes with the list"),
            ("recording-start --fps 25", "frameRate must be 30 or 60"),
            ("recording-start --codec vp9", "codec must be h264, hevc, av1"),
            ("fly", "unknown browser command"),
        ] {
            let error = read(&typed(line)).err().unwrap_or_else(|| panic!("{line}")).to_string();
            assert!(error.contains(why), "{line}: {error}");
        }
        let asked = read(&typed("fill --tab browser:x -q @e2 a")).unwrap();
        assert_eq!((asked.tab.as_deref(), asked.quiet), (Some("browser:x"), true));
        let asked = read(&typed("screenshot browser:x --output a.png")).unwrap();
        assert_eq!((asked.tab.as_deref(), asked.output.as_deref()), (Some("browser:x"), Some("a.png")));
    }
}
