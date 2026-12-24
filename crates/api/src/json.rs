//! JSON that is already written. A list of conversations or a page of messages leaves the journal as the
//! text it was stored as: nothing is decoded only to be encoded again.

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error},
};
use serde_json::value::RawValue;
use std::marker::PhantomData;

/// The JSON text of a `T`. The side that needs the value asks for it with [`Json::read`].
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Json<T>(Box<RawValue>, #[serde(skip)] PhantomData<fn() -> T>);

impl<T> Json<T> {
    /// Text that is known to be the JSON of a `T`: a row of the journal.
    pub fn trusted(text: String) -> Self {
        Self(RawValue::from_string(text).expect("stored JSON is valid"), PhantomData)
    }

    pub fn text(&self) -> &str {
        self.0.get()
    }

    /// `[a,b,c]` out of the texts of its items.
    pub fn list<I: AsRef<str>>(items: impl IntoIterator<Item = I>) -> Json<Vec<T>> {
        let mut text = String::from("[");
        for item in items {
            if text.len() > 1 {
                text.push(',');
            }
            text.push_str(item.as_ref());
        }
        text.push(']');
        Json::trusted(text)
    }
}

impl<T: Serialize> Json<T> {
    pub fn new(value: &T) -> Self {
        Self(serde_json::value::to_raw_value(value).expect("a record serialises"), PhantomData)
    }
}

impl<T: DeserializeOwned> Json<T> {
    pub fn read(&self) -> serde_json::Result<T> {
        serde_json::from_str(self.text())
    }
}

impl<T> Clone for Json<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl<T> std::fmt::Debug for Json<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

/// One JSON object with the fields of two, neither of which is read. No name may be in both.
pub fn merge(object: &str, more: &str) -> String {
    let start = object.trim_end().strip_suffix('}').expect("a JSON object").trim_end();
    let end = more.trim_start().strip_prefix('{').expect("a JSON object").trim_start();
    let comma = if start.ends_with('{') || end.starts_with('}') { "" } else { "," };
    format!("{start}{comma}{end}")
}

/// Reads a record written as two on top of each other. `flatten` cannot, once one of them holds a [`Json`].
pub(crate) fn split<'de, D, A, B>(text: D) -> Result<(A, B), D::Error>
where
    D: Deserializer<'de>,
    A: DeserializeOwned,
    B: DeserializeOwned,
{
    let text = Box::<RawValue>::deserialize(text)?;
    let read = serde_json::from_str(text.get()).and_then(|one| Ok((one, serde_json::from_str(text.get())?)));
    read.map_err(D::Error::custom)
}

/// Whether a mark is left out.
pub fn is_false(set: &bool) -> bool {
    !set
}

/// `skip_serializing_if` for a field the contract declares `field?: T`.
pub fn none<T>(value: &Option<T>) -> bool {
    value.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_json_is_spliced_without_being_read() {
        assert_eq!(Json::<u8>::list(["1", "2"]).read().unwrap(), [1, 2]);
        assert_eq!(Json::<u8>::list::<&str>([]).text(), "[]");
        assert_eq!(merge(r#"{"a":1}"#, r#"{"b":2}"#), r#"{"a":1,"b":2}"#);
        assert_eq!(merge("{}", r#"{"b":2}"#), r#"{"b":2}"#);
        assert_eq!(merge(r#"{"a":1}"#, "{ }"), r#"{"a":1}"#);
    }
}
