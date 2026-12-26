//! JSON that is already written. A list of conversations or a page of messages leaves the journal as the
//! text it was stored as: nothing is decoded only to be encoded again.

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error, IgnoredAny},
};
use serde_json::{Map, Value, value::RawValue};
use std::{borrow::Cow, marker::PhantomData};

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

/// Reads a value that is taken apart already. It goes by its text, so that the program holds one reader of each type and
/// not two: nothing that is read so is large, or read often.
pub fn from_value<T: DeserializeOwned>(value: &Value) -> serde_json::Result<T> {
    from_text(&value.to_string())
}

/// The same for who has written that text already.
pub fn from_text<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    let wrong = |text: &str| serde_json::from_str::<T>(text).err();
    serde_json::from_str(text).map_err(|error| of_value(text, &error, wrong))
}

/// Reads by [`from_value`] a part that serde takes out of a larger record, for `flatten` or for the `tag` of an enum:
/// the reader it has for those would be a second one of that part, and of all that is in it.
pub fn apart<'de, D: Deserializer<'de>, T: DeserializeOwned>(part: D) -> Result<T, D::Error> {
    from_value(&Value::deserialize(part)?).map_err(D::Error::custom)
}

/// The same error without its place, in a text that nobody has seen, and in the words that serde has for a value.
#[cold]
fn of_value(text: &str, error: &serde_json::Error, again: fn(&str) -> Option<serde_json::Error>) -> serde_json::Error {
    let told = error.to_string();
    let place = format!(" at line {} column {}", error.line(), error.column());
    let told = told.strip_suffix(&place).unwrap_or(&told);
    if told != "expected value" {
        return Error::custom(told);
    }
    // Said of a choice that is neither a word nor an object with one name. Of a second name it is said where the value
    // before it ends, and up to there nothing is wrong.
    let at = error.column();
    let is_wrong = text.get(..at).and_then(again).is_some_and(|error| !error.is_eof());
    let from = text.get(at.saturating_sub(1)..).filter(|_| is_wrong).unwrap_or_default();
    let given = serde_json::Deserializer::from_str(from).into_iter::<Value>().next().and_then(Result::ok);
    let given = given.unwrap_or_else(|| Value::Object(Map::new()));
    given.deserialize_enum("", &[], IgnoredAny).err().unwrap_or_else(|| Error::custom(told))
}

/// Takes a record apart, by its text as well.
pub fn to_value(record: &impl Serialize) -> serde_json::Result<Value> {
    serde_json::from_str(&serde_json::to_string(record)?)
}

/// Reads JSON that another program wrote. Many are written in JavaScript, whose own reader takes what ours refuses: half
/// of a character, a byte order mark before the text, and bytes that are no text.
pub fn read<T: DeserializeOwned>(text: impl AsRef<[u8]>) -> serde_json::Result<T> {
    serde_json::from_str(&mended(&text))
}

/// The text of such JSON, for a value that borrows from it.
pub fn mended<T: AsRef<[u8]> + ?Sized>(text: &T) -> Cow<'_, str> {
    let text = text.as_ref();
    match String::from_utf8_lossy(text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text)) {
        Cow::Borrowed(text) => whole(text),
        Cow::Owned(text) => whole(&text).into_owned().into(),
    }
}

/// The same JSON without halves of characters. A text that JavaScript cut in the middle of an emoji ends in `\ud83d`, which
/// becomes the character that a page shows for it.
pub fn whole(text: &str) -> Cow<'_, str> {
    if !["\\ud", "\\uD"].iter().any(|half| text.contains(half)) {
        return text.into();
    }
    let unit = |at: usize| u16::from_str_radix(text.get(at..at + 6)?.strip_prefix("\\u")?, 16).ok();
    let (mut mended, mut done, mut at) = (String::new(), 0, 0);
    while let Some(next) = text.as_bytes().get(at..).and_then(|rest| rest.iter().position(|byte| *byte == b'\\')) {
        at += next;
        at += match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                mended += &text[done..at];
                mended += "\\ufffd";
                done = at + 6;
                6
            }
            // A backslash that another one stands for begins nothing.
            _ => 2,
        };
    }
    if done == 0 { text.into() } else { (mended + &text[done..]).into() }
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
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn a_value_is_read_as_its_text_is_and_says_what_is_wrong_without_a_place() {
        let value = to_value(&[Some(0.1), None]).unwrap();
        assert_eq!(value, json!([0.1, null]));
        assert_eq!(from_value::<Vec<Option<f64>>>(&value).unwrap(), [Some(0.1), None]);
        let wrong = from_value::<Vec<u8>>(&value).unwrap_err().to_string();
        assert_eq!(wrong, serde_json::from_value::<Vec<u8>>(value).unwrap_err().to_string());
    }

    #[test]
    fn a_choice_is_refused_in_the_same_words() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum Choice {
            All,
            Only(u8),
        }
        for given in [json!(5), json!(-15), json!(null), json!([1, 2]), json!({}), json!({ "only": 5, "or": 1 })] {
            let value = json!({ "é": [{ "only": 5 }, "all", given] });
            let wrong = from_value::<BTreeMap<String, Vec<Choice>>>(&value).unwrap_err().to_string();
            let words = serde_json::from_value::<BTreeMap<String, Vec<Choice>>>(value).unwrap_err().to_string();
            assert_eq!(wrong, words);
        }
    }

    #[test]
    fn a_part_that_is_taken_out_is_read_as_the_rest_is() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Part {
            size: f64,
        }
        #[derive(Debug, PartialEq, Deserialize)]
        struct Whole {
            #[serde(flatten, deserialize_with = "apart")]
            part: Part,
            name: String,
        }
        let read = serde_json::from_str::<Whole>;
        let whole = Whole { part: Part { size: 0.1 }, name: "a".into() };
        assert_eq!(read(r#"{"name":"a","size":0.1,"more":null}"#).unwrap(), whole);
        assert_eq!(read(r#"{"name":"a"}"#).unwrap_err().to_string(), "missing field `size` at line 1 column 12");
    }

    #[test]
    fn written_json_is_spliced_without_being_read() {
        assert_eq!(Json::<u8>::list(["1", "2"]).read().unwrap(), [1, 2]);
        assert_eq!(Json::<u8>::list::<&str>([]).text(), "[]");
        assert_eq!(merge(r#"{"a":1}"#, r#"{"b":2}"#), r#"{"a":1,"b":2}"#);
        assert_eq!(merge("{}", r#"{"b":2}"#), r#"{"b":2}"#);
        assert_eq!(merge(r#"{"a":1}"#, "{ }"), r#"{"a":1}"#);
    }

    #[test]
    fn half_a_character_is_read_as_an_unknown_one() {
        let said = |text: &str| read::<String>(text).unwrap();
        assert_eq!(said(r#""one \ud83d""#), "one \u{fffd}");
        assert_eq!(said(r#""\uDE00\n two""#), "\u{fffd}\n two");
        assert_eq!(said(r#""\ud83d\ud83d\ude00\ud83dx \uD83D\uDE00""#), "\u{fffd}\u{1f600}\u{fffd}x \u{1f600}");
        assert_eq!(said(r#""C:\\ud83d\\""#), "C:\\ud83d\\", "no character at all");
        assert!(matches!(whole(r#""\ud83d\ude00""#), Cow::Borrowed(_)));
        assert_eq!(whole("{\"\\ud83d\\\u{e9}"), "{\"\\ufffd\\\u{e9}", "what is no JSON does no harm");
        assert!(read::<String>(r#""\ud83"#).is_err());
        assert_eq!(read::<String>(b"\xEF\xBB\xBF\"a\xFF\"").unwrap(), "a\u{fffd}");
    }
}
