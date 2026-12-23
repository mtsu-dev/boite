//! What was typed after `boite browser`: the options of `boite` itself, those of the command, and its text.

use crate::args::common;
use anyhow::{Context, Result, bail};
use serde::de::{DeserializeOwned, IntoDeserializer, value::Error as Unknown};
use std::str::FromStr;

/// The commands that end with a text, and how many words come before it. From there on, all of it is that text.
const TEXTS: [(&str, usize); 7] =
    [("fill", 1), ("type", 1), ("select", 1), ("dialog", 1), ("eval", 0), ("evaluate", 0), ("run", 1)];
/// The options of a browser command that a value follows, before its text.
const VALUED: [&str; 3] = ["--tab", "--about", "--usage"];

/// Whether the text of a command has begun, after these words.
fn is_text(words: &[String]) -> bool {
    let Some((command, rest)) = words.split_first() else { return false };
    let is_plain = |(at, word): &(usize, &String)| {
        (*word == "-" || !word.starts_with('-'))
            && !at.checked_sub(1).is_some_and(|before| VALUED.contains(&rest[before].as_str()))
    };
    let plain: Vec<_> = rest.iter().enumerate().filter(is_plain).map(|(_, word)| word.as_str()).collect();
    let before = match (command.as_str(), plain.first()) {
        ("recipe", Some(&"run")) => Some(2),
        ("recipe", Some(&"save")) => Some(3),
        ("recipe", _) => None,
        (command, _) => TEXTS.iter().find(|(name, _)| *name == command).map(|(_, before)| *before),
    };
    before.is_some_and(|before| plain.len() >= before)
}

pub fn ends_with_text(command: &str) -> bool {
    TEXTS.iter().any(|(name, _)| *name == command)
}

/// Puts the options that every command of `boite` takes before the words of this one, which have options of their own.
pub fn sort(typed: Vec<String>) -> Vec<String> {
    if typed.first().is_none_or(|word| word != "browser") {
        return typed;
    }
    let (mut ours, mut its, mut typed) = (vec![], vec![], typed.into_iter().skip(1));
    while let Some(word) = typed.next() {
        match common(&word) {
            _ if is_text(&its) => {
                its.push(word);
                break;
            }
            Some(has_value) => {
                ours.extend([Some(word), if has_value { typed.next() } else { None }].into_iter().flatten())
            }
            None if word == "--" => break,
            None => its.push(word),
        }
    }
    ["browser".into()].into_iter().chain(ours).chain(["--".into()]).chain(its).chain(typed).collect()
}

/// Words that are taken one after the other.
pub struct Words {
    pub command: String,
    pub rest: Vec<String>,
}

impl Words {
    pub fn new(command: &str, rest: &[String]) -> Self {
        Self { command: command.into(), rest: rest.to_vec() }
    }

    /// Whether an option is there. It is taken out.
    pub fn has(&mut self, names: &[&str]) -> bool {
        let before = self.rest.len();
        self.rest.retain(|word| !names.contains(&word.as_str()));
        self.rest.len() < before
    }

    pub fn option(&mut self, names: &[&str]) -> Result<Option<String>> {
        let place = |rest: &[String]| rest.iter().position(|word| names.contains(&word.as_str()));
        let Some(at) = place(&self.rest) else { return Ok(None) };
        let name = self.rest.remove(at);
        if at == self.rest.len() {
            bail!("browser {} {name} needs a value", self.command);
        }
        let value = self.rest.remove(at);
        if place(&self.rest).is_some() {
            bail!("browser {} accepts one {name}", self.command);
        }
        Ok(Some(value))
    }

    pub fn number<T: FromStr>(&mut self, names: &[&str]) -> Result<Option<T>> {
        let given = self.option(names)?;
        given.map(|text| self.whole(names[0], &text)).transpose()
    }

    pub fn whole<T: FromStr>(&self, what: &str, text: &str) -> Result<T> {
        text.parse().ok().with_context(|| format!("browser {} {what} must be an integer, not {text}", self.command))
    }

    pub fn next(&mut self) -> Option<String> {
        (!self.rest.is_empty()).then(|| self.rest.remove(0))
    }

    pub fn need(&mut self, what: &str) -> Result<String> {
        let word = self.next().filter(|word| !word.is_empty());
        word.with_context(|| format!("browser {} needs {what}; boite browser help lists the commands", self.command))
    }

    /// One of the words the contract knows.
    pub fn one<T: DeserializeOwned>(&mut self, what: &str) -> Result<T> {
        let word = self.need(what)?;
        one(&word).with_context(|| format!("browser {} takes {what}, not {word}", self.command))
    }

    /// All that is left, as one text.
    pub fn text(&mut self) -> Option<String> {
        (!self.rest.is_empty()).then(|| std::mem::take(&mut self.rest).join(" "))
    }

    pub fn none(&self) -> Result<()> {
        match self.rest.first() {
            Some(word) => {
                bail!("browser {} does not take {word:?}; boite browser help lists the commands", self.command)
            }
            None => Ok(()),
        }
    }

    /// The tab a script begins in, which is named right before its name or right after it: what follows is its own.
    pub fn script(&mut self, what: &str) -> Result<(String, Option<String>)> {
        let mut tab = self.leading_tab()?;
        let name = self.next().filter(|name| !name.is_empty());
        let name = name.with_context(|| format!("browser {} needs {what}", self.command))?;
        if let Some(after) = self.leading_tab()? {
            if tab.is_some() {
                bail!("browser {} accepts one --tab", self.command);
            }
            tab = Some(after);
        }
        Ok((name, tab))
    }

    fn leading_tab(&mut self) -> Result<Option<String>> {
        if self.rest.first().is_none_or(|word| word != "--tab") {
            return Ok(None);
        }
        self.next();
        let tab = self.next().filter(|tab| !tab.is_empty());
        tab.map(Some).with_context(|| format!("browser {} --tab needs a tab id", self.command))
    }
}

pub fn one<T: DeserializeOwned>(word: &str) -> Option<T> {
    T::deserialize(IntoDeserializer::<Unknown>::into_deserializer(word)).ok()
}

#[cfg(test)]
mod tests {
    use super::sort;

    #[test]
    fn the_options_of_every_command_come_first() {
        for (typed, sorted) in [
            ("browser get text @e1 --json", "browser --json -- get text @e1"),
            ("browser fill --json @e1 --json", "browser --json -- fill @e1 --json"),
            ("browser --thread t fill @e1 a --json", "browser --thread t -- fill @e1 a --json"),
            ("browser eval f(1) --thread x", "browser -- eval f(1) --thread x"),
            ("browser run --tab browser:x a.js --json", "browser -- run --tab browser:x a.js --json"),
            ("browser run - --json", "browser -- run - --json"),
            ("browser run --json -- a.js --thread", "browser --json -- run a.js --thread"),
            ("browser profiles add A B --json", "browser --json -- profiles add A B"),
            (
                "browser recipe run --json --tab browser:x find --json",
                "browser --json -- recipe run --tab browser:x find --json",
            ),
            ("browser recipe save find --about x - --thread q", "browser -- recipe save find --about x - --thread q"),
            ("browser recipe show find --json", "browser --json -- recipe show find"),
            ("ask --json x", "ask --json x"),
        ] {
            assert_eq!(sort(typed.split(' ').map(Into::into).collect()).join(" "), sorted);
        }
    }
}
