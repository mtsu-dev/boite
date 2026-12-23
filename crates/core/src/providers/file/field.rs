//! One field of a provider's file while it is checked: where it is, what it holds, and what it should hold.

use api::policy::Fault;
use serde_json::{Map, Value};

pub type Checked<T = ()> = Result<T, Box<Wrong>>;

/// What is wrong with a file, before anyone says which.
pub struct Wrong {
    pub field: String,
    pub expected: String,
    pub message: String,
}

impl Wrong {
    pub fn of(self, file: &str) -> Fault {
        Fault { file: file.into(), field: self.field, expected: self.expected, message: self.message }
    }
}

#[derive(Clone)]
pub struct Field<'a> {
    pub name: String,
    /// Nothing at all is `null` too.
    value: &'a Value,
}

impl<'a> Field<'a> {
    pub fn new(name: impl Into<String>, value: &'a Value) -> Self {
        Self { name: name.into(), value }
    }

    pub fn wrong<T>(&self, expected: impl Into<String>, message: impl Into<String>) -> Checked<T> {
        Err(Box::new(Wrong { field: self.name.clone(), expected: expected.into(), message: message.into() }))
    }

    pub fn must_be<T>(&self, expected: &str) -> Checked<T> {
        self.wrong(expected, format!("{} must be {expected}", self.name))
    }

    fn map(&self) -> Checked<&'a Map<String, Value>> {
        self.value.as_object().map_or_else(|| self.must_be("an object"), Ok)
    }

    /// Refuses what is no object, and the first field in it that is not `known`.
    pub fn holds(&self, known: &[&str]) -> Checked {
        match self.map()?.keys().find(|key| !known.contains(&key.as_str())) {
            Some(key) => {
                let unknown = self.at(key);
                unknown.wrong(format!("one of: {}", known.join(", ")), format!("unknown field {}", unknown.name))
            }
            None => Ok(()),
        }
    }

    pub fn at(&self, key: &str) -> Field<'a> {
        let name = if self.name.is_empty() { key.into() } else { format!("{}.{key}", self.name) };
        Field { name, value: &self.value[key] }
    }

    /// `None` when the file does not name it.
    pub fn given(&self, key: &str) -> Option<Field<'a>> {
        self.value.get(key).map(|_| self.at(key))
    }

    pub fn fields(&self) -> Checked<Vec<(&'a str, Field<'a>)>> {
        Ok(self.map()?.keys().map(|key| (key.as_str(), self.at(key))).collect())
    }

    pub fn text(&self) -> Checked<&'a str> {
        match self.value.as_str() {
            Some(text) if !text.is_empty() => Ok(text),
            _ => self.must_be("a non-empty string"),
        }
    }

    pub fn is_text(&self) -> bool {
        self.value.is_string()
    }

    pub fn is(&self, value: &Value) -> bool {
        self.value == value
    }

    pub fn flag(&self) -> Checked<bool> {
        self.value.as_bool().map_or_else(|| self.must_be("a boolean"), Ok)
    }

    pub fn number(&self) -> Checked<u64> {
        match self.value.as_u64() {
            Some(number) if (1..1 << 53).contains(&number) => Ok(number),
            _ => {
                self.wrong("a positive whole number of bytes", format!("{} must be a positive whole number", self.name))
            }
        }
    }

    pub fn list(&self) -> Checked<Vec<Field<'a>>> {
        let Some(all) = self.value.as_array() else { return self.must_be("an array") };
        let item = |(at, value)| Field { name: format!("{}[{at}]", self.name), value };
        Ok(all.iter().enumerate().map(item).collect())
    }

    pub fn texts(&self) -> Checked<Vec<&'a str>> {
        self.list()?.iter().map(Field::text).collect()
    }

    pub fn is_map_of_texts(&self) -> Checked {
        self.fields()?.iter().try_for_each(|(_, field)| field.text().map(drop))
    }

    /// One of a few words, `what` being what they are.
    pub fn word(&self, what: &str, words: &[&str]) -> Checked<&'a str> {
        let word = self.text()?;
        if words.contains(&word) {
            return Ok(word);
        }
        self.wrong(format!("one of: {}", words.join(", ")), format!("unknown {what} {word}"))
    }
}

/// Whether a path starts at the root of a disk, on any system.
pub fn is_rooted(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '\\']) || bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub fn climbs(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| part == "..")
}
