//! The mouse and the keyboard of a tab, as the browser takes them from a person.

use crate::tab::Tab;
use anyhow::{Context, Result, bail};
use api::browser::{Button, Modifier};
use serde_json::{Value, json};
use std::ops::RangeInclusive;

/// A text longer than this is put in at once, as if pasted.
const TYPED: usize = 200;

pub const ALT: u32 = 1;
pub const CONTROL: u32 = 2;
pub const META: u32 = 4;
pub const SHIFT: u32 = 8;

pub fn bits(modifiers: &[Modifier]) -> u32 {
    let bit = |held: &Modifier| match held {
        Modifier::Alt => ALT,
        Modifier::Control => CONTROL,
        Modifier::Meta => META,
        Modifier::Shift => SHIFT,
    };
    modifiers.iter().map(bit).fold(0, |all, one| all | one)
}

/// A key as a page is told it.
#[derive(Debug, PartialEq)]
struct Key {
    name: String,
    /// Where it is on a keyboard.
    code: String,
    number: u32,
    text: Option<String>,
}

/// Reads `Enter`, `a`, `Control+Shift+a`.
fn key(said: &str) -> Result<(u32, Key)> {
    let (mut held, mut rest) = (0, said);
    while let Some((modifier, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty()) {
        held |= match modifier {
            "Control" | "Ctrl" => CONTROL,
            "Alt" => ALT,
            "Shift" => SHIFT,
            "Meta" | "Cmd" => META,
            _ => bail!("{modifier} is held by no key; use Control, Alt, Shift or Meta, as in Control+a"),
        };
        rest = after;
    }
    let named = |code: &str, number, text: Option<&str>| Key {
        name: if rest == "Space" { " " } else { rest }.into(),
        code: code.into(),
        number,
        text: text.map(Into::into),
    };
    let key = match rest {
        "Enter" => named(rest, 13, Some("\r")),
        "Tab" => named(rest, 9, None),
        "Escape" => named(rest, 27, None),
        "Backspace" => named(rest, 8, None),
        "Delete" => named(rest, 46, None),
        "Insert" => named(rest, 45, None),
        "Space" => named(rest, 32, Some(" ")),
        "ArrowLeft" => named(rest, 37, None),
        "ArrowUp" => named(rest, 38, None),
        "ArrowRight" => named(rest, 39, None),
        "ArrowDown" => named(rest, 40, None),
        "Home" => named(rest, 36, None),
        "End" => named(rest, 35, None),
        "PageUp" => named(rest, 33, None),
        "PageDown" => named(rest, 34, None),
        _ => match rest.strip_prefix('F').and_then(|number| number.parse().ok()) {
            Some(number @ 1..=12) => named(rest, 111 + number, None),
            _ => letter(rest)?,
        },
    };
    Ok((held, key))
}

fn letter(said: &str) -> Result<Key> {
    let mut letters = said.chars();
    let letter = letters.next().context("no key was named")?;
    if letters.next().is_some() {
        bail!("{said} is no key; use Enter, Tab, Escape, Backspace, Delete, an arrow (ArrowDown), F5 or one character");
    }
    let upper = letter.to_ascii_uppercase();
    let (code, number) = match upper {
        'A'..='Z' => (format!("Key{upper}"), upper.into()),
        '0'..='9' => (format!("Digit{upper}"), upper.into()),
        ' ' => ("Space".into(), 32),
        _ => (String::new(), 0),
    };
    Ok(Key { name: letter.into(), code, number, text: Some(letter.into()) })
}

impl Tab {
    pub(crate) async fn press(&self, said: &str) -> Result<()> {
        let (held, key) = key(said)?;
        self.strike(held, key).await
    }

    async fn strike(&self, held: u32, key: Key) -> Result<()> {
        let mut event = json!({
            "type": "rawKeyDown", "modifiers": held, "key": key.name, "code": key.code, "windowsVirtualKeyCode": key.number,
        });
        if let Some(text) = key.text.filter(|_| held & (CONTROL | META | ALT) == 0) {
            (event["type"], event["text"]) = ("keyDown".into(), text.into());
        } else if held & (CONTROL | META) != 0 && key.number == 'A' as u32 {
            // Only some systems turn these keys into the command by themselves.
            event["commands"] = json!(["selectAll"]);
        }
        self.session.order("Input.dispatchKeyEvent", event.clone()).await?;
        event["type"] = "keyUp".into();
        event.as_object_mut().map(|event| (event.remove("text"), event.remove("commands")));
        self.session.order("Input.dispatchKeyEvent", event).await
    }

    /// Types into what has the focus.
    pub(crate) async fn type_text(&self, text: &str) -> Result<()> {
        if text.len() > TYPED || !text.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
            return self.session.order("Input.insertText", json!({ "text": text })).await;
        }
        for typed in text.chars() {
            let key = letter(typed.encode_utf8(&mut [0; 4]))?;
            self.strike(if typed.is_ascii_uppercase() { SHIFT } else { 0 }, key).await?;
        }
        Ok(())
    }

    /// Clicks as often as it says: `1..=2` is a double click, and `2..=2` only the second one of it.
    pub(crate) async fn click(
        &self,
        x: f64,
        y: f64,
        button: Button,
        clicks: RangeInclusive<u32>,
        held: u32,
    ) -> Result<()> {
        self.mouse("mouseMoved", x, y, json!({ "modifiers": held })).await?;
        let (name, pressed) = match button {
            Button::Left => ("left", 1),
            Button::Right => ("right", 2),
            Button::Middle => ("middle", 4),
            Button::Back => ("back", 8),
            Button::Forward => ("forward", 16),
        };
        for nth in clicks {
            let mut event = json!({ "button": name, "buttons": pressed, "clickCount": nth, "modifiers": held });
            self.mouse("mousePressed", x, y, event.clone()).await?;
            event["buttons"] = 0.into();
            self.mouse("mouseReleased", x, y, event).await?;
        }
        Ok(())
    }

    /// One event of the mouse, with what `more` says of it.
    pub(crate) async fn mouse(&self, kind: &str, x: f64, y: f64, mut more: Value) -> Result<()> {
        (more["type"], more["x"], more["y"]) = (kind.into(), x.into(), y.into());
        self.session.order("Input.dispatchMouseEvent", more).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_read_as_it_is_said() {
        let of = |name: &str, code: &str, number, text: Option<&str>| Key {
            name: name.into(),
            code: code.into(),
            number,
            text: text.map(Into::into),
        };
        for (said, held, key) in [
            ("Enter", 0, of("Enter", "Enter", 13, Some("\r"))),
            ("Control+Shift+a", CONTROL | SHIFT, of("a", "KeyA", 65, Some("a"))),
            ("+", 0, of("+", "", 0, Some("+"))),
            ("Control++", CONTROL, of("+", "", 0, Some("+"))),
            ("F12", 0, of("F12", "F12", 123, None)),
            ("Space", 0, of(" ", "Space", 32, Some(" "))),
        ] {
            assert_eq!(super::key(said).unwrap(), (held, key), "{said}");
        }
        for said in ["", "F13", "Hyper+a", "Return"] {
            assert!(key(said).is_err(), "{said}");
        }
    }
}
