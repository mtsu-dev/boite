//! What a bar measures: a number as people write it, and its unit. Two of them are compared only when both are of one
//! family, and nothing is guessed when a comma could mean two things.

/// What the rows of `bars` measure, each as a share of the longest, or nothing when they do not compare.
pub fn shares(values: &[&str]) -> Option<Vec<f32>> {
    let read = |comma| values.iter().map(|value| value_of(value, comma)).collect::<Option<Vec<_>>>();
    let mut all = read(false)?;
    let is = |all: &[Value], style| all.iter().any(|value| value.style == style);
    if is(&all, Style::Comma) {
        if is(&all, Style::Point) {
            return None;
        }
        if is(&all, Style::Either) {
            all = read(true)?;
        }
    }
    let family = &all.first()?.family;
    let longest = all.iter().map(|value| value.amount).fold(0.0, f64::max);
    if !longest.is_finite() || all.iter().any(|value| value.family != *family) {
        return None;
    }
    let whole = if family == "%" && longest <= 100.0 { 100.0 } else { longest };
    Some(all.iter().map(|value| if whole > 0.0 { (value.amount / whole) as f32 } else { 0.0 }).collect())
}

/// What a comma is in a number.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Comma,
    Point,
    /// `1,250` is a thousand here and one and a quarter there.
    Either,
    None,
}

struct Value {
    family: String,
    amount: f64,
    style: Style,
}

fn space(sign: char) -> bool {
    matches!(sign, ' ' | '\t' | '\u{a0}' | '\u{202f}')
}

fn money(sign: char) -> bool {
    matches!(sign, '$' | '\u{a2}'..='\u{a5}' | '\u{20a0}'..='\u{20c0}')
}

fn value_of(text: &str, comma: bool) -> Option<Value> {
    let text = text.trim();
    let (sign, text) = match text.chars().next().filter(|sign| money(*sign)) {
        Some(sign) => (Some(sign), text[sign.len_utf8()..].trim_start_matches(space)),
        None => (None, text),
    };
    let (number, unit) = text.split_at(number(text)?);
    let (family, scale) = unit_of(sign, unit.trim())?;
    let style = style(number);
    let clean: String = number.chars().filter(|sign| !space(*sign)).collect();
    let decimal = style == Style::Comma || style == Style::Either && comma;
    let clean = if decimal { clean.replace(',', ".") } else { clean.replace(',', "") };
    Some(Value { family, amount: clean.parse::<f64>().ok()? * scale, style })
}

/// How long the number is that a text begins with.
fn number(text: &str) -> Option<usize> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    if end == 0 {
        let after = text.strip_prefix('.').map(digits).filter(|count| *count > 0)?;
        return Some(after + 1);
    }
    // Groups of three after the first, all with the same sign between them.
    let mut between = None;
    if (1..=3).contains(&end) && !text.starts_with('0') {
        while let Some(sign) = text[end..].chars().next().filter(|sign| (*sign == ',' || space(*sign)) && *sign != '\t')
        {
            let group = &text[end + sign.len_utf8()..];
            if digits(group) != 3 || between.is_some_and(|between| (between == ',') != (sign == ',')) {
                break;
            }
            between = Some(sign);
            end += sign.len_utf8() + 3;
        }
    }
    let rest = &text[end..];
    let point = rest.starts_with('.') || rest.starts_with(',') && between != Some(',');
    let after = if point { digits(&rest[1..]) } else { 0 };
    Some(if after > 0 { end + 1 + after } else { end })
}

fn style(number: &str) -> Style {
    let commas = number.matches(',').count();
    if number.contains(space) {
        return if commas > 0 {
            Style::Comma
        } else if number.contains('.') {
            Style::Point
        } else {
            Style::None
        };
    }
    let thousand = |number: &str| {
        let (before, after) = number.split_once(',')?;
        Some((1..=3).contains(&before.len()) && !before.starts_with('0') && after.len() == 3)
    };
    match commas {
        _ if number.contains('.') => Style::Point,
        0 => Style::None,
        1 if thousand(number) == Some(true) => Style::Either,
        1 => Style::Comma,
        _ => Style::Point,
    }
}

/// The units that compare with others. Bits and bytes stay apart, and `m` is no million.
const UNITS: [(&str, &str, f64); 38] = [
    ("ns", "time", 1e-9),
    ("us", "time", 1e-6),
    ("\u{b5}s", "time", 1e-6),
    ("\u{3bc}s", "time", 1e-6),
    ("ms", "time", 1e-3),
    ("s", "time", 1.0),
    ("sec", "time", 1.0),
    ("min", "time", 60.0),
    ("h", "time", 3600.0),
    ("b", "bits", 1.0),
    ("kb", "bits", 1e3),
    ("Kb", "bits", 1e3),
    ("Mb", "bits", 1e6),
    ("Gb", "bits", 1e9),
    ("Tb", "bits", 1e12),
    ("Kib", "bits", 1024.0),
    ("Mib", "bits", 1_048_576.0),
    ("Gib", "bits", 1_073_741_824.0),
    ("B", "bytes", 1.0),
    ("kB", "bytes", 1e3),
    ("KB", "bytes", 1e3),
    ("MB", "bytes", 1e6),
    ("GB", "bytes", 1e9),
    ("TB", "bytes", 1e12),
    ("KiB", "bytes", 1024.0),
    ("MiB", "bytes", 1_048_576.0),
    ("GiB", "bytes", 1_073_741_824.0),
    ("TiB", "bytes", 1_099_511_627_776.0),
    // The way French writes them.
    ("o", "octets", 1.0),
    ("ko", "octets", 1e3),
    ("Mo", "octets", 1e6),
    ("Go", "octets", 1e9),
    ("", "count", 1.0),
    ("k", "count", 1e3),
    ("K", "count", 1e3),
    ("M", "count", 1e6),
    ("bn", "count", 1e9),
    ("Bn", "count", 1e9),
];

/// The family of a unit, and how many of its smallest it is.
fn unit_of(sign: Option<char>, unit: &str) -> Option<(String, f64)> {
    let many = |unit: &str| {
        let known = UNITS.iter().find(|(name, family, _)| *name == unit && *family == "count" && !unit.is_empty());
        known.map(|(.., scale)| *scale)
    };
    if unit.chars().count() > 16 {
        return None;
    }
    if let Some(sign) = sign {
        return match unit {
            "" => Some((sign.into(), 1.0)),
            unit if unit.starts_with('/') && unit.len() > 1 => Some((format!("{sign}{unit}"), 1.0)),
            unit => Some((sign.into(), many(unit)?)),
        };
    }
    if let Some((_, family, scale)) = UNITS.iter().find(|(name, ..)| *name == unit) {
        return Some(((*family).into(), *scale));
    }
    if let Some((at, sign)) = unit.char_indices().find(|(_, sign)| money(*sign)) {
        let (before, after) = (unit[..at].trim(), &unit[at + sign.len_utf8()..]);
        return match (before, after) {
            ("", "") => Some((sign.into(), 1.0)),
            ("", after) if after.starts_with('/') && after.len() > 1 => Some((format!("{sign}{after}"), 1.0)),
            (before, "") => Some((sign.into(), many(before)?)),
            _ => None,
        };
    }
    let begins = unit.starts_with(|sign: char| sign.is_alphabetic() || "%\u{b0}".contains(sign));
    let plain = !unit.contains(|sign: char| sign.is_ascii_digit());
    let parts = unit.split([' ', '\t', '/']).count();
    (begins && plain && parts <= 2).then(|| (unit.into(), 1.0))
}

#[cfg(test)]
mod tests {
    use super::shares;

    #[test]
    fn rows_compare_when_they_measure_the_same() {
        let close = |values: &[&str], expected: &[f32]| {
            let found = shares(values).unwrap_or_else(|| panic!("{values:?}"));
            let same = found.iter().zip(expected).all(|(one, other)| (one - other).abs() < 1e-4);
            assert!(same && found.len() == expected.len(), "{values:?}: {found:?}");
        };
        close(&["50%", "12.5 %"], &[0.5, 0.125]);
        close(&["150%", "75%"], &[1.0, 0.5]);
        close(&["1 250 ms", "2.5 s"], &[0.5, 1.0]);
        close(&["1,250", "2,500.0"], &[0.5, 1.0]);
        close(&["1,250", "2,5"], &[0.5, 1.0]);
        close(&["$1.5k", "$750"], &[1.0, 0.5]);
        close(&["3 k\u{20ac}", "1500\u{20ac}"], &[1.0, 0.5]);
        close(&["4 req/s", "2 req/s"], &[1.0, 0.5]);
        close(&["1 Mo", "500 ko"], &[1.0, 0.5]);
        close(&["0", "0"], &[0.0, 0.0]);
        for apart in [&["1 kb", "1 MB"][..], &["2,5", "4.2"], &["3 s", "3"], &["-1"], &["a lot"], &["$5", "5\u{20ac}"]]
        {
            assert_eq!(shares(apart), None, "{apart:?}");
        }
    }
}
