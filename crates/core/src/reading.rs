//! Reads JSON that somebody wrote, and says which of its values is wrong.
//!
//! The first reading is made for the text that is right, and knows no path. When it fails, the place is found by
//! reading again and again from the start, to the end of one value or of another: a text that is cut short is
//! wrong for being short, until the cut comes after the value that is wrong. So the program holds one reader of
//! each type, where one that keeps the path as it goes would be a second.

use serde::de::DeserializeOwned;
use serde_json::Error;

/// What is wrong, and the path of the value it is in: `parts[2].text`, or nothing for the whole.
#[derive(Debug, PartialEq)]
pub struct Misread {
    pub path: String,
    pub reason: String,
}

pub fn read<T: DeserializeOwned>(text: &str) -> Result<T, Misread> {
    serde_json::from_str(text).map_err(|error| misread(text, &error, |start| serde_json::from_str::<T>(start).err()))
}

/// The same for the text of a value that was taken apart, in the words of [`api::from_value`].
pub fn read_value<T: DeserializeOwned>(text: &str) -> Result<T, Misread> {
    api::from_text(text).map_err(|error| {
        let path = read::<T>(text).err().map(|wrong| wrong.path).unwrap_or_default();
        Misread { path, reason: error.to_string() }
    })
}

#[cold]
fn misread(text: &str, error: &Error, again: fn(&str) -> Option<Error>) -> Misread {
    let reason = error.to_string();
    let reason = match reason.strip_suffix(&format!(" at line {} column {}", error.line(), error.column())) {
        Some(reason) => reason.to_owned(),
        None => reason,
    };
    let mut cuts = vec![];
    walk(text, &mut |at, _, _| cuts.push(at));
    let first = cuts.partition_point(|at| again(&text[..*at]).is_none_or(|error| error.is_eof()));
    let mut wrong = String::new();
    walk(text, &mut |at, open, is_name| {
        if cuts.get(first) == Some(&at) {
            // These are said of the object, not of what it calls so, and of a list that is too long. The last one is
            // of a choice with a second name.
            let is_of_names =
                ["duplicate field", "unknown variant", "expected value"].iter().any(|of| reason.starts_with(of));
            let is_of_outer = is_name && is_of_names || reason == "trailing characters";
            wrong = path(&open[..open.len().saturating_sub(is_of_outer.into())]);
        }
    });
    if wrong.is_empty() {
        wrong = shared(text, &reason, again).unwrap_or_default();
    }
    Misread { path: wrong, reason }
}

/// How many fields may be the wrong one.
const MOST: usize = 8;

/// The field that is wrong when only the end of the whole told: what several objects have in common is a struct of its
/// own there, which is read once all fields are known. What its reader says has the value, so that is looked for. One
/// that is read as it comes was right.
fn shared(text: &str, reason: &str, again: fn(&str) -> Option<Error>) -> Option<String> {
    let mut fields: Vec<(&str, usize, usize)> = vec![];
    walk(text, &mut |at, open, is_name| match open {
        [Open { item: None, name }] if is_name => fields.push((name, at, at)),
        [Open { item: None, .. }] => fields.iter_mut().last().into_iter().for_each(|field| field.2 = at),
        _ => {}
    });
    let is_said = |value: &str| {
        let value = value.trim_start_matches(|c: char| c == ':' || c.is_ascii_whitespace());
        let id = || serde_json::from_str::<String>(value).is_ok_and(|id| reason.ends_with(&format!(", got {id:?}")));
        // `invalid type: integer `5`, expected a string`, in which nothing but the end is of its reader.
        let kind =
            serde_json::from_str::<()>(value).map_or_else(|error| error.to_string(), |()| "invalid type: null,".into());
        kind.split_once(" expected unit").is_some_and(|(kind, _)| reason.starts_with(kind))
            || reason.starts_with("invalid type: null,") && value == "null"
            || id()
    };
    let is_last = |at: usize, name_end: usize| {
        let cut = format!("{}:[[[]]]", &text[..name_end]);
        at > name_end && again(&cut).is_none_or(|error| error.is_eof())
    };
    let mut said = fields.into_iter().filter(|(_, from, to)| is_said(&text[*from..*to])).take(MOST);
    let (name, ..) = said.find(|(_, from, to)| is_last(*to, *from))?;
    serde_json::from_str(name).ok()
}

/// An object or a list that is open, and which value of it this is about.
struct Open<'a> {
    /// How many items came before, in a list.
    item: Option<usize>,
    /// Its name as it is written, in an object.
    name: &'a str,
}

/// Tells each place where a text can be cut that is JSON, and in what the value is that ends there, or whose name does,
/// or that opens there. A path is as long as its value is deep, so none is made here.
fn walk<'a>(text: &'a str, tell: &mut dyn FnMut(usize, &[Open<'a>], bool)) {
    let bytes = text.as_bytes();
    let (mut open, mut at, mut is_name) = (Vec::<Open>::new(), 0, false);
    while let Some(byte) = bytes.get(at) {
        let start = at;
        at += 1;
        match byte {
            b'{' | b'[' => {
                tell(at, &open, false);
                is_name = *byte == b'{';
                open.push(Open { item: (!is_name).then_some(0), name: "" });
            }
            b'}' | b']' => {
                is_name = false;
                open.pop();
                tell(at, &open, false);
            }
            b',' => match open.last_mut() {
                Some(Open { item: Some(item), .. }) => *item += 1,
                _ => is_name = true,
            },
            b':' => is_name = false,
            byte if byte.is_ascii_whitespace() => {}
            byte => {
                at = if *byte == b'"' { end_of_text(bytes, at) } else { end_of_word(bytes, at) };
                if let Some(open) = open.last_mut().filter(|_| is_name) {
                    open.name = &text[start..at];
                }
                tell(at, &open, is_name);
            }
        }
    }
}

fn path(open: &[Open]) -> String {
    let mut path = String::new();
    for Open { item, name } in open {
        match item {
            Some(item) => path += &format!("[{item}]"),
            None => {
                path += if path.is_empty() { "" } else { "." };
                path += &serde_json::from_str::<String>(name).unwrap_or_default();
            }
        }
    }
    path
}

/// Of a text whose first quote is before `at`.
fn end_of_text(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(|byte| *byte != b'"') {
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    bytes.len().min(at + 1)
}

/// Of a number, of `true`, `false` or `null`.
fn end_of_word(bytes: &[u8], at: usize) -> usize {
    let is_over = |byte: &u8| byte.is_ascii_whitespace() || matches!(byte, b',' | b'}' | b']');
    at + bytes[at..].iter().take_while(|byte| !is_over(byte)).count()
}

#[cfg(test)]
#[expect(dead_code, reason = "only whether it reads is asked")]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Order {
        id: Id,
        #[serde(default)]
        lines: Vec<Line>,
        #[serde(default)]
        by_name: BTreeMap<String, Kind>,
        #[serde(default)]
        kind: Option<Kind>,
        #[serde(default)]
        from: Vec<Nowhere>,
        #[serde(default)]
        paid: Vec<Paid>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Paid {
        Card(u8),
    }

    #[derive(Debug, Deserialize)]
    struct Nowhere {}

    #[derive(Debug, Deserialize)]
    struct Line {
        count: u32,
        #[serde(flatten)]
        more: More,
    }

    #[derive(Debug, Deserialize)]
    struct More {
        price: f64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "type", rename_all = "camelCase")]
    enum Kind {
        Parcel { weight: u8 },
        Letter,
    }

    #[derive(Debug, Deserialize)]
    #[serde(try_from = "String")]
    struct Id(String);

    impl TryFrom<String> for Id {
        type Error = String;

        fn try_from(id: String) -> Result<Self, String> {
            if id.starts_with("ord_") { Ok(Self(id)) } else { Err(format!("no id: {id}")) }
        }
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Shared {
        count: u32,
        #[serde(flatten)]
        who: Who,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Who {
        #[serde(default)]
        thread_id: Option<api::ThreadId>,
        #[serde(default)]
        price: Option<f64>,
    }

    #[test]
    fn a_field_that_objects_share_is_named() {
        for (text, path) in [
            (r#"{"count":1,"threadId":5}"#, "threadId"),
            (r#"{"threadId":"zzz","count":1}"#, "threadId"),
            (r#"{"count":1,"threadId":1}"#, "threadId"),
            (r#"{"count":1, "price" : {"threadId":5}}"#, "price"),
            (r#"{"count":1,"price":"a \" b"}"#, "price"),
            (r#"{"price":1,"count":"1"}"#, "count"),
            (r#"{"price":1}"#, ""),
            ("5", ""),
        ] {
            let wrong = read::<Shared>(text).expect_err(text);
            assert_eq!(wrong.path, path, "{text}: {}", wrong.reason);
        }
    }

    #[test]
    fn what_is_wrong_is_found() {
        for (text, path, reason) in [
            ("5", "", "invalid type: integer `5`, expected struct Order"),
            ("{}", "", "missing field `id`"),
            // The first and the last value of an object, whose reader ends on the same letter as the object.
            (r#"{"id": 5, "lines": []}"#, "id", "invalid type: integer `5`, expected a string"),
            (r#"{"lines": [], "id": "x"}"#, "id", "no id: x"),
            (r#"{ "id" : "ord_1" , "lines" : null }"#, "lines", "invalid type: null, expected a sequence"),
            (r#"{"id":"ord_1","lines":{"0":1}}"#, "lines", "invalid type: map, expected a sequence"),
            (r#"{"id":"ord_1","lines":[{"count":1,"price":1},{"count":-1}]}"#, "lines[1].count", "invalid value"),
            (r#"{"id":"ord_1","lines":[{"count":1,"price":1},[true]]}"#, "lines[1]", "invalid type: sequence"),
            // What a reader sees only once it has the whole object is said of the object.
            (r#"{"id":"ord_1","lines":[{"count":1,"price":"}"}]}"#, "lines[0]", "invalid type: string \"}\""),
            (r#"{"id":"ord_1","byName":{"a \" b":{"type":"letter"},"c":{}}}"#, "byName.c", "missing field `type`"),
            (r#"{"id":"ord_1","kind":{"type":"parcel","weight":256}}"#, "kind", "invalid value: integer `256`"),
            (r#"{"id":"ord_1","colour":"red","kind":null}"#, "colour", "unknown field `colour`"),
            (r#"{"id":"ord_1","id":"ord_2"}"#, "", "duplicate field `id`"),
            (r#"{"id":"ord_1","from":[{},"x"]}"#, "from[1]", "invalid type: string"),
            (r#"{"id":"ord_1","from":[{},[5]]}"#, "from[1]", "trailing characters"),
            (r#"{"id":"ord_1","paid":[{"card":1},{}]}"#, "paid[1]", "expected value"),
            (r#"{"id":"ord_1","paid":[{"card":1,"cash":1}]}"#, "paid[0]", "expected value"),
        ] {
            let wrong = read::<Order>(text).expect_err(text);
            assert_eq!(wrong.path, path, "{text}: {}", wrong.reason);
            assert!(wrong.reason.starts_with(reason), "{text}: {}", wrong.reason);
        }
        assert!(read::<Order>(r#"{"id":"ord_1","lines":[{"count":1,"price":1}],"kind":{"type":"letter"}}"#).is_ok());
    }

    /// A reader that calls every error its own hides that the text was only cut short, and is blamed for what comes next.
    #[test]
    fn a_field_with_a_reader_of_its_own_is_blamed_for_itself_alone() {
        let wrong = |text| read::<api::accounts::SetAlertParams>(text).unwrap_err();
        let missing = wrong(r#"{"period":"weekly","thresholds":[20,70]}"#);
        assert_eq!((&*missing.path, &*missing.reason), ("", "missing field `accountId`"));
        assert_eq!(wrong(r#"{"accountId":"a","period":"weekly","thresholds":[20,100]}"#).path, "thresholds");
        assert_eq!(wrong(r#"{"thresholds":[20],"period":"daily","accountId":"a"}"#).path, "period");
    }

    /// A path for each of these values would be 15 GB.
    #[test]
    fn a_text_that_is_deep_takes_no_more_than_one_that_is_long() {
        let deep = 100_000;
        let text = format!(r#"{{"id":{}{}}}"#, "[".repeat(deep), "]".repeat(deep));
        let wrong = read::<serde_json::Value>(&text).unwrap_err();
        assert_eq!((wrong.path, wrong.reason), (format!("id{}", "[0]".repeat(126)), "recursion limit exceeded".into()));
    }
}
