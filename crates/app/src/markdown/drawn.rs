//! The fences that are drawn from a few plain lines: `steps`, `options`, `bars`, `stats` and `decisions`. A line is an
//! item, `|` parts its fields, and `* ` at its start sets it apart. What does not read so stays code.

mod look;

pub use look::draw;

use super::values::shares;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Steps,
    Options,
    Bars,
    Stats,
    Decisions,
}

#[derive(Debug, Default, PartialEq)]
pub struct Item {
    pub is_apart: bool,
    pub title: String,
    pub value: String,
    /// Of the longest bar.
    pub share: f32,
    pub detail: String,
}

const MOST: usize = 30;

impl Kind {
    pub fn of(name: &str) -> Option<Self> {
        Some(match name {
            "steps" => Self::Steps,
            "options" => Self::Options,
            "bars" => Self::Bars,
            "stats" => Self::Stats,
            "decisions" => Self::Decisions,
            _ => return None,
        })
    }

    /// The items of a block, or nothing when it is to stay code.
    pub fn read(self, code: &str) -> Option<Vec<Item>> {
        let lines: Vec<_> = code.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        if lines.is_empty() || lines.len() > MOST {
            return None;
        }
        let mut items = lines.into_iter().map(|line| self.item(line)).collect::<Option<Vec<_>>>()?;
        if self == Self::Bars {
            let shares = shares(&items.iter().map(|item| &*item.value).collect::<Vec<_>>())?;
            items.iter_mut().zip(shares).for_each(|(item, share)| item.share = share);
        }
        Some(items)
    }

    fn item(self, line: &str) -> Option<Item> {
        let apart = line.strip_prefix('*').filter(|rest| rest.starts_with(char::is_whitespace));
        let mut rest = apart.unwrap_or(line).trim();
        if self == Self::Steps {
            rest = unnumbered(rest);
        }
        let measured = matches!(self, Self::Bars | Self::Stats);
        let least = if measured { 2 } else { 1 };
        let fields = fields(rest);
        if fields.len() < least || fields.len() > least + 1 || fields[..least].iter().any(String::is_empty) {
            return None;
        }
        let mut fields = fields.into_iter();
        Some(Item {
            is_apart: apart.is_some(),
            title: fields.next()?,
            value: if measured { fields.next()? } else { String::new() },
            share: 0.0,
            detail: fields.next().unwrap_or_default(),
        })
    }
}

/// A step without the number or the dash that a person puts before it.
fn unnumbered(line: &str) -> &str {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = match digits {
        0 => line.strip_prefix(['-', '+']),
        1..=3 => line[digits..].strip_prefix(['.', ')']),
        _ => None,
    };
    rest.filter(|rest| rest.starts_with(char::is_whitespace)).map_or(line, str::trim_start)
}

/// `\|` is a pipe of its field. What else is escaped stays so for the words to read.
fn fields(line: &str) -> Vec<String> {
    let (mut fields, mut field) = (Vec::new(), String::new());
    let mut signs = line.chars();
    while let Some(sign) = signs.next() {
        match sign {
            '\\' => match signs.next() {
                Some('|') => field.push('|'),
                next => field.extend(Some('\\').into_iter().chain(next)),
            },
            '|' => fields.push(std::mem::take(&mut field).trim().to_string()),
            sign => field.push(sign),
        }
    }
    fields.push(field.trim().to_string());
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_read_line_by_line_or_stays_code() {
        let item = |is_apart, title: &str, value: &str, detail: &str| Item {
            is_apart,
            title: title.into(),
            value: value.into(),
            share: 0.0,
            detail: detail.into(),
        };
        let steps = Kind::Steps.read("1. Count | by hand\n\n* - Write \\| send\n3 bikes").unwrap();
        assert_eq!(
            steps,
            [item(false, "Count", "", "by hand"), item(true, "Write | send", "", ""), item(false, "3 bikes", "", "")]
        );
        assert_eq!(Kind::Stats.read("Bikes | 12 | +3").unwrap(), [item(false, "Bikes", "12", "+3")]);
        let bars = Kind::Bars.read("A | 5 s\n* B | 500 ms").unwrap();
        assert_eq!((bars[0].share, bars[1].share, bars[1].is_apart), (1.0, 0.1, true));
        for (kind, code) in [
            (Kind::Steps, ""),
            (Kind::Steps, "a | b | c"),
            (Kind::Options, "| b"),
            (Kind::Bars, "a"),
            (Kind::Bars, "a | b"),
            (Kind::Stats, "a | "),
        ] {
            assert_eq!(kind.read(code), None, "{kind:?} {code:?}");
        }
    }
}
