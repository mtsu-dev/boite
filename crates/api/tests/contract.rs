//! The names here and who may use them, against `packages/contracts`: the contract of the clients in TypeScript, which
//! decides for as long as there are any.

use std::{collections::HashSet, fs, path::Path};

/// What only the window in Rust asks for.
const OURS: [&str; 2] = ["turns.steps", "turn.step"];

/// The strings of the declaration `name` in `text`: all of them, or the first of each line.
fn listed<'a>(text: &'a str, name: &str, only_first: bool) -> HashSet<&'a str> {
    let start = text.find(&format!("export const {name}")).unwrap_or_else(|| panic!("no {name}"));
    let end = start + text[start..].find("\n]);").unwrap();
    let lines = text[start..end].lines().map(|line| line.split("//").next().unwrap());
    lines.flat_map(|line| line.split('\'').skip(1).step_by(2).take(if only_first { 1 } else { usize::MAX })).collect()
}

#[test]
fn names_and_callers_are_those_of_the_typescript_contract() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |folder: &Path, ending: &str| -> String {
        let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
        files
            .filter(|file| file.to_str().unwrap().ends_with(ending))
            .map(|file| fs::read_to_string(file).unwrap())
            .collect()
    };
    let (ours, theirs) = (read(&here.join("src"), ".rs"), read(&here.join("../../packages/contracts/src"), ".ts"));
    let access = fs::read_to_string(here.join("../../packages/contracts/src/access.ts")).unwrap();
    let known: HashSet<_> =
        theirs.lines().filter_map(|line| line.strip_prefix("  '")?.split_once("':").map(|(name, _)| name)).collect();
    let methods = (listed(&access, "DEVICE_METHODS", false), listed(&access, "AGENT_METHODS", true));
    let events = (listed(&access, "DEVICE_EVENTS", false), listed(&access, "AGENT_EVENTS", false));

    let mut wrong = vec![];
    for line in ours.lines().filter(|line| !line.trim_start().starts_with("//") && !line.contains("\"hello\"")) {
        let Some((_, rest)) = line.split_once(" = \"") else { continue };
        let Some((name, rest)) = rest.split_once('"').filter(|(name, _)| !OURS.contains(name)) else { continue };
        let (devices, agents) = match rest {
            _ if rest.starts_with(" (") => &methods,
            _ if rest.starts_with(", |") => &events,
            _ => continue,
        };
        let callers = rest.rsplit(", ").next().unwrap();
        let may = (callers.contains("DEVICE"), callers.contains("AGENT"));
        let should = (devices.contains(name), agents.contains(name));
        if !known.contains(name) {
            wrong.push(format!("{name} is not in the contract"));
        } else if may != should {
            wrong.push(format!("{name}: (device, agent) is {may:?}, and should be {should:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
