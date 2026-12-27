//! What is read a line at a time: a text, a list of names with their values, and what changed.

use super::{Kind, Scan};

impl Scan<'_> {
    pub(super) fn prose(&mut self) {
        let rest = self.rest();
        if rest.starts_with("<!--") {
            return self.put(self.to("-->", 4), Kind::Remark);
        }
        if rest.starts_with('[')
            && let Some(end) = rest[..self.line()].find("](")
            && let Some(close) = rest[end..self.line()].find(')')
        {
            self.put(1, Kind::Plain);
            self.put(end - 1, Kind::Value);
            return self.put(close + 1, Kind::Plain);
        }
        let mut signs = rest.char_indices().skip(1);
        let next = signs.find(|(_, sign)| matches!(sign, '<' | '[')).map_or(rest.len(), |(at, _)| at);
        self.put(next, Kind::Plain);
    }

    /// One line of names and their values.
    pub(super) fn pair(&mut self) {
        let (line, count) = (self.rest(), self.line());
        let line = &line[..count];
        let start = line.len() - line.trim_start().trim_start_matches("- ").trim_start().len();
        let said = &line[start..];
        if said.starts_with('#') || said.starts_with("---") || said.starts_with('%') {
            self.put(count, Kind::Remark);
        } else {
            // After the colon that ends the name, or from the start in a list.
            let name = said.find(": ").or_else(|| said.ends_with(':').then(|| said.len() - 1));
            let name = name.filter(|_| !said.starts_with(['[', '{']));
            let from = start + name.map_or(0, |at| at + 1);
            let value = &line[from..];
            let remark = if value.trim_start().starts_with(['"', '\'']) {
                let sign = if value.trim_start().starts_with('"') { '"' } else { '\'' };
                value.rfind(sign).and_then(|end| Some(end + value[end..].find(" #")?))
            } else {
                value.find(" #")
            };
            let remark = from + remark.unwrap_or(value.len());
            let bare = line[from..remark].trim();
            let kind = if bare.starts_with(['|', '>', '&', '*', '!']) { Kind::Plain } else { Kind::Value };
            self.put(from, Kind::Plain);
            self.put(remark - from, kind);
            self.put(count - remark, Kind::Remark);
        }
        self.put(usize::from(self.next().is_some()), Kind::Plain);
    }

    /// One line of what changed.
    pub(super) fn change(&mut self) {
        let count = self.line();
        let kind = match self.next() {
            _ if ["+++", "---", "diff ", "index "].iter().any(|sign| self.rest().starts_with(sign)) => Kind::Remark,
            Some('@') => Kind::Remark,
            Some('+') => Kind::Come,
            Some('-') => Kind::Gone,
            _ => Kind::Plain,
        };
        self.put(count, kind);
        self.put(usize::from(self.next().is_some()), Kind::Plain);
    }
}
