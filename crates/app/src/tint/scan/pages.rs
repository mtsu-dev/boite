//! A page, and its styles.

use super::{
    super::languages::{Language, among, language},
    Kind, Scan, names,
};

impl Scan<'_> {
    pub(super) fn markup(&mut self) {
        let rest = self.rest();
        if rest.starts_with("<!--") {
            return self.put(self.to("-->", 4), Kind::Remark);
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            return self.put(self.to(">", 2), Kind::Remark);
        }
        let tag = rest
            .strip_prefix('<')
            .is_some_and(|rest| rest.starts_with(|sign: char| sign.is_alphabetic() || sign == '/'));
        if !tag {
            let first = usize::from(rest.starts_with('<'));
            let next = rest[first..].find('<').map_or(rest.len(), |at| at + first);
            return self.put(next, Kind::Plain);
        }
        let name = rest[1..].to_string();
        let name = &name[..name.find(|sign: char| !names(sign)).unwrap_or(name.len())];
        // The values of its attributes.
        while let Some(sign) = self.next() {
            match sign {
                '>' => {
                    self.put(1, Kind::Plain);
                    break;
                }
                '"' | '\'' => {
                    let count = self.to(if sign == '"' { "\"" } else { "'" }, 1);
                    self.put(count, Kind::Value);
                }
                '{' => self.put(self.balanced('{', '}'), Kind::Plain),
                sign => self.put(sign.len_utf8(), Kind::Plain),
            }
        }
        let inside = match name {
            "script" => language("", Some("typescript")),
            "style" => language("", Some("scss")),
            _ => None,
        };
        if let Some(inside) = inside {
            let end = self.rest().find(&format!("</{name}")).map_or(self.text.len(), |at| self.at + at);
            // A text that nobody closed ends with its part.
            let mut part = Scan { text: &self.text[self.at..end], at: 0, spans: Vec::new() };
            part.read(inside, end - self.at);
            for (to, kind) in part.spans {
                let from = self.at - (end - part.text.len());
                self.put(to - from, kind);
            }
        }
    }

    pub(super) fn style(&mut self, language: &Language) {
        if self.remark(language) {
            return;
        }
        let Some(sign) = self.next() else { return };
        let before = self.before();
        let count = self.word("-");
        let after = self.rest().get(count..).unwrap_or_default();
        match sign {
            '"' | '\'' => {
                let quote = language.quotes.iter().find(|quote| quote.opens.starts_with(sign));
                self.put(quote.map_or(1, |quote| self.quoted(quote)), Kind::Value);
            }
            '@' => self.put(1 + self.rest()[1..].find(|sign| !names(sign) && sign != '-').unwrap_or(0), Kind::Word),
            '!' => self.put(1 + self.rest()[1..].find(|sign| !names(sign)).unwrap_or(0), Kind::Remark),
            '#' if self.is_value() => {
                self.put(1 + self.rest()[1..].find(|sign| !names(sign)).unwrap_or(0), Kind::Value);
            }
            '-' | '+' if !self.rest()[1..].starts_with(|sign: char| sign.is_ascii_digit()) => {
                self.put(self.word("-+").max(1), Kind::Plain);
            }
            sign if sign.is_ascii_digit() => {
                let unit = usize::from(self.rest()[self.number()..].starts_with('%'));
                self.put(self.number() + unit, Kind::Value);
            }
            sign if names(sign) => {
                let part = before.is_some_and(|sign| ".#$:-&".contains(sign) || names(sign));
                let word = self.rest()[..count].to_string();
                let tag = !part && among(TAGS, &word) && self.ends() == Some('{');
                let does = after.starts_with('(') && !part;
                self.put(count, if tag || does { Kind::Word } else { Kind::Plain });
            }
            sign => self.put(sign.len_utf8(), Kind::Plain),
        }
    }

    /// Whether this is after the colon of a rule, and not in the names of what it is for.
    fn is_value(&self) -> bool {
        let before = &self.text[..self.at];
        let start = before.rfind([';', '{', '}']).map_or(0, |at| at + 1);
        before[start..].contains(':') && self.ends() != Some('{')
    }

    /// What ends the names or the rule that is being read.
    fn ends(&self) -> Option<char> {
        self.rest().chars().find(|sign| ";{}".contains(*sign))
    }
}

/// The parts of a page that a style names.
const TAGS: &str = "\
    a article aside audio b blockquote body button canvas code dd details dialog div dl dt em fieldset figcaption \
    figure footer form h1 h2 h3 h4 h5 h6 header hr html i iframe img input kbd label legend li main mark menu nav \
    ol option p picture pre progress section select small span strong summary svg table tbody td textarea th tr";
