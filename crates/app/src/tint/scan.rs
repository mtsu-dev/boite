//! Cuts a code into what a reader tells apart: words of the language, values, and remarks. It knows no more than that,
//! so it reads a text once, from its first letter to its last, and never fails.

mod lines;
mod pages;

use super::languages::{Language, Quote, among};

/// What a part of a code is. All the rest has the ink of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Word,
    Value,
    Remark,
    Come,
    Gone,
}

/// How a language is read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Code,
    /// One where a slash may begin an expression, and a text holds code.
    Script,
    Shell,
    Markup,
    Style,
    Json,
    Prose,
    Pairs,
    Changes,
}

/// Where each part ends, and what it is.
pub type Spans = Vec<(usize, Kind)>;

struct Scan<'a> {
    text: &'a str,
    at: usize,
    spans: Spans,
}

/// The parts of a text, which cover it whole.
pub fn scan(text: &str, language: &Language) -> Spans {
    let mut scan = Scan { text, at: 0, spans: Vec::new() };
    scan.read(language, text.len());
    scan.spans
}

fn names(sign: char) -> bool {
    sign.is_alphanumeric() || sign == '_'
}

impl Scan<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn next(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn before(&self) -> Option<char> {
        self.text[..self.at].chars().next_back()
    }

    /// Whether only spaces come before this on its line.
    fn begins(&self) -> bool {
        let line = self.text[..self.at].rfind('\n').map_or(0, |end| end + 1);
        self.text[line..self.at].trim().is_empty()
    }

    fn put(&mut self, count: usize, kind: Kind) {
        if count == 0 {
            return;
        }
        self.at += count;
        match self.spans.last_mut() {
            Some((end, last)) if *last == kind => *end = self.at,
            _ => self.spans.push((self.at, kind)),
        }
    }

    /// Up to the end of the line, which stays.
    fn line(&self) -> usize {
        self.rest().find('\n').unwrap_or(self.rest().len())
    }

    /// Up to the end of this, or of the text.
    fn to(&self, sign: &str, from: usize) -> usize {
        let rest = self.rest();
        rest.get(from..).and_then(|rest| rest.find(sign)).map_or(rest.len(), |at| from + at + sign.len())
    }

    fn word(&self, more: &str) -> usize {
        self.rest().find(|sign: char| !names(sign) && !more.contains(sign)).unwrap_or(self.rest().len())
    }

    /// How long a number is, with its unit.
    fn number(&self) -> usize {
        let (bytes, mut count) = (self.rest().as_bytes(), 1);
        while let Some(sign) = bytes.get(count) {
            let part = match sign {
                b'.' => bytes.get(count + 1).is_some_and(u8::is_ascii_digit),
                b'+' | b'-' => bytes[count - 1].eq_ignore_ascii_case(&b'e') && !bytes.starts_with(b"0x"),
                sign => sign.is_ascii_alphanumeric() || *sign == b'_',
            };
            if !part {
                break;
            }
            count += 1;
        }
        count
    }

    fn read(&mut self, language: &Language, end: usize) {
        while self.at < end {
            match language.way {
                Way::Markup => self.markup(),
                Way::Style => self.style(language),
                Way::Prose => self.prose(),
                Way::Pairs => self.pair(),
                Way::Changes => self.change(),
                Way::Code | Way::Script | Way::Shell | Way::Json => self.code(language),
            }
        }
    }

    fn remark(&mut self, language: &Language) -> bool {
        let rest = self.rest();
        // In a shell a sign inside a word begins nothing.
        let apart = language.way != Way::Shell || self.before().is_none_or(|sign| sign.is_whitespace() || sign == ';');
        let count = if let Some((_, close)) = language.remarks.filter(|(open, _)| rest.starts_with(open)) {
            self.to(close, 2)
        } else if apart && language.remark.iter().any(|open| rest.starts_with(open)) {
            self.line()
        } else {
            return false;
        };
        self.put(count, Kind::Remark);
        true
    }

    fn quoted(&self, quote: &Quote) -> usize {
        let (rest, mut at) = (self.rest(), quote.opens.len());
        loop {
            let left = &rest[at..];
            if left.is_empty() || left.starts_with(quote.closes) {
                return rest.len().min(at + quote.closes.len());
            }
            let sign = left.chars().next().map_or(1, char::len_utf8);
            if left.starts_with('\n') && !quote.on {
                return at;
            }
            at += sign;
            if quote.escapes && left.starts_with('\\') {
                at += rest[at..].chars().next().map_or(0, char::len_utf8);
            }
        }
    }

    fn code(&mut self, language: &Language) {
        // What is for the compiler comes before the remarks, which may begin with the same sign.
        if language.meta.iter().any(|sign| self.rest().starts_with(sign)) && self.meta(language) {
            return;
        }
        if self.remark(language) {
            return;
        }
        let Some(sign) = self.next() else { return };
        if let Some(quote) = language.quotes.iter().find(|quote| self.rest().starts_with(quote.opens)) {
            let count = match quote.opens {
                // The life of a borrow is no letter.
                "'" if language.name == "rust" => {
                    let life = self.rest()[1..].starts_with(names)
                        && !self.rest()[1..].chars().nth(1).is_some_and(|sign| sign == '\'');
                    if life {
                        let count = 1 + self.rest()[1..].find(|sign| !names(sign)).unwrap_or(0);
                        return self.put(count, Kind::Plain);
                    }
                    self.quoted(quote)
                }
                "`" if language.way == Way::Script => self.template(),
                _ => self.quoted(quote),
            };
            let key = language.way == Way::Json && self.rest()[count..].trim_start().starts_with(':');
            return self.put(count, if key { Kind::Plain } else { Kind::Value });
        }
        if sign.is_ascii_digit() {
            // `$1` and `#1` are names.
            let kind = if self.before().is_some_and(|sign| "$#".contains(sign))
                || language.way == Way::Shell && !language.loud
            {
                Kind::Plain
            } else {
                Kind::Value
            };
            return self.put(self.number(), kind);
        }
        if names(sign) || sign == '$' || sign == '-' && language.way == Way::Shell {
            return self.name(language);
        }
        if sign == '/' && language.way == Way::Script && self.is_expression() {
            return self.expression();
        }
        self.put(sign.len_utf8(), Kind::Plain);
    }

    fn meta(&mut self, language: &Language) -> bool {
        let rest = self.rest();
        let count = match language.name {
            "rust" => self.balanced('[', ']'),
            "php" if rest.starts_with("#[") => self.balanced('[', ']'),
            "php" => {
                if rest.starts_with("<?php") {
                    5
                } else {
                    2
                }
            }
            // The line goes on after a backslash.
            "c" | "cpp" | "csharp" if self.begins() => {
                let mut count = self.line();
                while rest[..count].trim_end().ends_with('\\') && count < rest.len() {
                    count += 1 + rest[count + 1..].find('\n').unwrap_or(rest.len() - count - 1);
                }
                count
            }
            "makefile" if self.begins() => 1 + rest[1..].find(|sign| !names(sign)).unwrap_or(rest.len() - 1),
            "c" | "cpp" | "csharp" | "makefile" => return false,
            // `@name.other`
            _ if self.before().is_none_or(|sign| !names(sign)) => {
                1 + rest[1..].find(|sign| !names(sign) && sign != '.').unwrap_or(rest.len() - 1)
            }
            _ => return false,
        };
        self.put(count, Kind::Remark);
        true
    }

    /// Up to the bracket that closes the first one, both included.
    fn balanced(&self, open: char, close: char) -> usize {
        let mut depth = 0;
        for (at, sign) in self.rest().char_indices() {
            if sign == open {
                depth += 1;
            } else if sign == close {
                depth -= 1;
                if depth == 0 {
                    return at + close.len_utf8();
                }
            }
        }
        self.rest().len()
    }

    fn name(&mut self, language: &Language) {
        let more = if language.way == Way::Shell { "-$" } else { "$" };
        let count = self.word(more).max(1);
        let word = &self.rest()[..count];
        let lower = if language.loud { word.to_lowercase() } else { String::new() };
        let known = if language.loud { &*lower } else { word };
        // A field may have the name of a word.
        let field = self.before() == Some('.') && !self.text[..self.at].ends_with("..") || self.before() == Some('$');
        let call = self.rest()[count..].starts_with('!') && !self.rest()[count..].starts_with("!=");
        let kind = if among(language.values, known) {
            Kind::Value
        } else if among(language.words, known) && !field
            || language.name == "rust" && call
            || language.name == "powershell" && !word.starts_with('-') && word.contains('-')
        {
            Kind::Word
        } else {
            Kind::Plain
        };
        self.put(count, kind);
    }

    /// A text with code in it: `${` goes on to the bracket that closes it, over the texts that are in there.
    fn template(&self) -> usize {
        let bytes = self.rest().as_bytes();
        // For each text that is open, how many brackets are in the code of it that is being read.
        let (mut at, mut open) = (1, vec![0_usize]);
        while at < bytes.len() {
            let in_code = open.last().is_some_and(|depth| *depth > 0);
            match bytes[at] {
                b'\\' => at += 1,
                b'`' if in_code => open.push(0),
                b'`' => {
                    open.pop();
                    if open.is_empty() {
                        return at + 1;
                    }
                }
                b'$' if !in_code && bytes.get(at + 1) == Some(&b'{') => {
                    at += 1;
                    open.last_mut().into_iter().for_each(|depth| *depth = 1);
                }
                b'{' if in_code => open.last_mut().into_iter().for_each(|depth| *depth += 1),
                b'}' if in_code => open.last_mut().into_iter().for_each(|depth| *depth -= 1),
                _ => {}
            }
            at += 1;
        }
        bytes.len()
    }

    /// Whether a slash is one of a pattern, and not of a division: it is after a sign, or after a word like `return`.
    fn is_expression(&self) -> bool {
        let before = self.text[..self.at].trim_end();
        let word = &before[before
            .rfind(|sign| !names(sign))
            .map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8))..];
        let free = before.is_empty()
            || before.ends_with(|sign| "(,=:[!&|?{};+-*%~^<>".contains(sign)) && !before.ends_with("</")
            || ["return", "typeof", "case", "in", "of", "await"].contains(&word);
        free && self.rest()[..self.line()][1..].contains('/') && !before.ends_with('<')
    }

    fn expression(&mut self) {
        let (rest, mut set, mut skip) = (&self.rest()[..self.line()], false, false);
        for (at, sign) in rest.char_indices().skip(1) {
            match sign {
                _ if skip => skip = false,
                '\\' => skip = true,
                '[' => set = true,
                ']' => set = false,
                '/' if !set => {
                    let flags =
                        rest[at + 1..].find(|sign: char| !sign.is_ascii_lowercase()).unwrap_or(rest.len() - at - 1);
                    return self.put(at + 1 + flags, Kind::Value);
                }
                _ => {}
            }
        }
        self.put(1, Kind::Plain);
    }
}

#[cfg(test)]
mod tests;
