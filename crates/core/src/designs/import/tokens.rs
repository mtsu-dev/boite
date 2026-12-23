//! The variables of a design, and a control for those that one can turn.

use crate::words;
use api::designs::{Control, Number, Tweak};

const TWEAKS: usize = 12;

/// Variables as a style.
pub fn css(variables: &[(String, String)]) -> String {
    let rules: String = variables.iter().map(|(name, value)| format!("  {name}: {value};\n")).collect();
    format!(":root {{\n{rules}}}\n")
}

/// A control for each variable that is a color or a length.
pub fn tweaks(variables: &[(String, String)]) -> Vec<Tweak> {
    variables.iter().filter_map(|(name, value)| tweak(name, value)).take(TWEAKS).collect()
}

fn tweak(variable: &str, value: &str) -> Option<Tweak> {
    let name = variable.trim_start_matches("--");
    let is_color = value.strip_prefix('#').is_some_and(|hex| hex.bytes().all(|digit| digit.is_ascii_hexdigit()));
    let is_length = ["radius", "gap", "space", "pad", "font", "size"].iter().any(|word| name.contains(word));
    let length = || {
        let unit = ["rem", "px"].into_iter().find(|unit| value.ends_with(unit))?;
        Some((unit, value.strip_suffix(unit)?.parse::<f64>().ok().filter(|length| length.is_finite())?))
    };
    let (kind, range) = match length().filter(|_| is_length) {
        Some(range) => (Control::Range, Some(range)),
        None if is_color => (Control::Color, None),
        None => return None,
    };
    let steps = range.map(|(unit, length)| {
        let (least, step) = if unit == "px" { (32.0, 1.0) } else { (4.0, 0.125) };
        (Number((length * 2.0).ceil().max(least)), Number(step), unit.to_string())
    });
    let short = ["figma-", "color-", "radius-", "space-"].iter().find_map(|start| name.strip_prefix(start));
    let label = short.unwrap_or(name).replace(['-', '_'], " ");
    let label = label.chars().take(1).flat_map(char::to_uppercase).chain(label.chars().skip(1)).take(60).collect();
    Some(Tweak {
        id: words::start(&format!("tw_{name}"), 48),
        label,
        variable: variable.into(),
        kind,
        value: value.into(),
        min: range.map(|_| Number(0.0)),
        max: steps.as_ref().map(|(most, ..)| *most),
        step: steps.as_ref().map(|(_, step, _)| *step),
        unit: steps.map(|(.., unit)| unit),
        options: None,
    })
}
