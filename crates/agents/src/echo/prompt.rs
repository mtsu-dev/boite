//! What a prompt asks of the test agent.

use serde_json::json;
use std::{mem, ops::Range};

/// What can stand at the start of a line, after its slash.
const DIRECTIVES: &[&str] = &[
    "alive", "alone", "allow", "aside", "ask", "build", "busy", "cached", "call", "choose", "compact", "context",
    "crowded", "cut", "deaf", "drop", "fail", "flood", "forget", "hear", "leave", "limit", "linger", "lose", "notice",
    "open", "pause", "permit", "quit", "run", "say", "shell", "show", "signout", "slow", "suggest", "tasks", "think",
    "told", "tool", "type", "used", "wake", "wonder",
];

/// The words in brackets of the TypeScript core's test agent, and the directive that does it. What follows the colon
/// of a bracket goes after the directive.
const BRACKETS: &[(&str, With, &str)] = &[
    ("sleep", With::Number, "/pause"),
    ("tool", With::Perhaps, "/call"),
    ("tool-stream", With::Nothing, "/type"),
    ("command", With::Number, "/build"),
    ("diff", With::Nothing, "/show diff"),
    ("doc", With::Nothing, "/show doc"),
    ("image", With::Nothing, "/show image"),
    ("permission", With::Perhaps, "/permit"),
    ("permission-file", With::Words, "/open"),
    ("question", With::Nothing, "/choose"),
    ("think", With::Nothing, "/think"),
    ("compact", With::Nothing, "/compact"),
    ("compact-unmeasured", With::Nothing, "/compact unmeasured"),
    ("spawn", With::Words, "/shell"),
    // Whatever it says comes from a process here.
    ("process", With::Nothing, "/pause 0"),
    ("flood", With::Number, "/flood"),
    ("error", With::Nothing, "/fail echo error requested"),
    ("notice", With::Nothing, "/notice echo notice requested"),
    ("capacity", With::Number, "/crowded"),
    ("usage-limit", With::Number, "/limit"),
    // For a prompt that comes as a JSON string. That core has no such word.
    ("wonder", With::Words, "/wonder"),
];
/// The one it also knows without its brackets.
const QUESTION: &str = "question";
/// What was said before was done then.
const PAST: [&str; 3] = ["conversation-history", "interrupted-user-messages", "recent-history"];

/// What a bracket has after its name. Any other is a text in brackets.
enum With {
    Nothing,
    Number,
    Perhaps,
    Words,
}

impl With {
    fn fits(&self, rest: Option<&str>) -> bool {
        let is_number = |text: &str| text.parse::<i64>().is_ok();
        match self {
            Self::Nothing => rest.is_none(),
            Self::Number => rest.is_some_and(is_number),
            Self::Perhaps => rest.is_none_or(is_number),
            Self::Words => rest.is_some(),
        }
    }
}

/// What a prompt has it do next: a directive, or words to repeat.
#[derive(Debug, PartialEq)]
pub struct Step {
    pub acts: bool,
    pub line: String,
}

impl Step {
    fn says(text: &str) -> Self {
        Self { acts: false, line: text.into() }
    }
}

/// What it is told, in its order: every letter of it but for the directives.
pub fn steps(prompt: &str) -> Vec<Step> {
    if let Some(text) = prompt.strip_prefix("/shout ") {
        return vec![Step::says(&text.to_uppercase())];
    }
    let prompt = &unfold(prompt);
    let past: Vec<_> = PAST.iter().flat_map(|tag| blocks(prompt, tag)).collect();
    let is_past = |at: usize| past.iter().any(|block| block.contains(&at));
    let (mut steps, mut said, mut at) = (vec![], 0, 0);
    for line in prompt.split_inclusive('\n') {
        let start = at;
        at += line.len();
        if is_directive(line) && !is_past(start) {
            split(prompt, said..start, is_past, &mut steps);
            steps.push(Step { acts: true, line: line.trim_end_matches(['\r', '\n']).into() });
            said = at;
        }
    }
    split(prompt, said..at, is_past, &mut steps);
    steps
}

/// Parts a text at its brackets.
fn split(prompt: &str, text: Range<usize>, is_past: impl Fn(usize) -> bool, steps: &mut Vec<Step>) {
    let (mut said, mut at) = (text.start, text.start);
    while let Some((place, directive)) = bracket(&prompt[at..text.end]) {
        let place = at + place.start..at + place.end;
        at = place.end;
        if is_past(place.start) {
            continue;
        }
        if said < place.start {
            steps.push(Step::says(&prompt[said..place.start]));
        }
        steps.push(Step { acts: true, line: directive });
        said = at;
    }
    if said < text.end {
        steps.push(Step::says(&prompt[said..text.end]));
    }
}

/// What another agent is told comes as one JSON string, on a line of its own: it stands for the lines in it, which may
/// have what a third one said.
fn unfold(prompt: &str) -> String {
    let read = |line: &str| {
        let text = unfold(&serde_json::from_str::<String>(line).ok()?);
        Some(if line.ends_with('\n') { text + "\n" } else { text })
    };
    prompt.split_inclusive('\n').map(|line| read(line).unwrap_or_else(|| line.into())).collect()
}

/// Where a prompt has blocks with this tag.
fn blocks(prompt: &str, tag: &str) -> Vec<Range<usize>> {
    let (open, close) = (format!("<{tag}>\n"), format!("\n</{tag}>"));
    let (mut found, mut at) = (vec![], 0);
    while let Some(start) = prompt[at..].find(&open).map(|start| at + start) {
        let Some(end) = prompt[start + open.len()..].find(&close) else { break };
        at = start + open.len() + end + close.len();
        found.push(start..at);
    }
    found
}

fn is_directive(line: &str) -> bool {
    let name = line.strip_prefix('/').and_then(|rest| rest.split_whitespace().next());
    name.is_some_and(|name| DIRECTIVES.contains(&name))
}

/// Whether a prompt has the agent give back what is added to its turn, and whether it has it take any.
pub fn hears(prompt: &str) -> (bool, bool) {
    let steps = steps(prompt);
    let says = |word: &str| steps.iter().any(|step| step.acts && step.line == word);
    (says("/deaf"), !says("/alone"))
}

/// The first bracket of a text, and the directive it is.
fn bracket(text: &str) -> Option<(Range<usize>, String)> {
    let found = text.match_indices('[').find_map(|(start, _)| {
        let end = start + text[start..].find(']')?;
        let inside = &text[start + 1..end];
        let (name, with) = inside.split_once(':').map_or((inside, None), |(name, with)| (name, Some(with)));
        let (.., directive) = BRACKETS.iter().find(|(known, takes, _)| *known == name && takes.fits(with))?;
        Some((start..end + 1, format!("{directive} {}", with.unwrap_or_default()).trim_end().to_string()))
    });
    // Quoted, it is a value in a letter.
    let is_near = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '"';
    let word = text
        .match_indices(QUESTION)
        .map(|(start, _)| start..start + QUESTION.len())
        .find(|place| !text[..place.start].ends_with(is_near) && !text[place.end..].starts_with(is_near));
    let word = word.map(|place| (place, "/choose".to_string()));
    match (found, word) {
        (Some(found), Some(word)) if word.0.start < found.0.start => Some(word),
        (found, word) => found.or(word),
    }
}

/// The words of a prompt, without what it has to do.
pub fn spoken(steps: &[Step], between: &str) -> String {
    let said: Vec<_> = steps.iter().filter(|step| !step.acts).map(|step| &*step.line).collect();
    said.join(between).trim().into()
}

/// What it answers apart from a conversation: what was meant for this, else an answer or a title made of what it is
/// shown, which may be images alone.
pub fn aside(prompt: &str, sees: bool) -> Vec<Step> {
    let told: Vec<_> = prompt.lines().filter_map(|line| line.strip_prefix("/aside ")).collect();
    let inside = |tag: &str| {
        let (_, rest) = prompt.split_once(&format!("<{tag}>\n"))?;
        Some(rest.rsplit_once(&format!("\n</{tag}>"))?.0)
    };
    if !told.is_empty() {
        return steps(&told.join("\n"));
    }
    let made = match inside("side-question") {
        Some(question) => Some(format!("Side answer: {question}")),
        // A list to say in another language: this agent speaks one.
        None if let Some(list) = prompt.lines().last().filter(|line| line.starts_with("[{")) => Some(list.into()),
        // A command that a person wrote is no subject.
        None => {
            let lines = inside("user").unwrap_or_default().split_inclusive('\n');
            let subject = spoken(&steps(&lines.filter(|line| !line.starts_with('/')).collect::<String>()), " ");
            title(if subject.is_empty() && sees { "image" } else { &subject })
        }
    };
    made.map(|line| Step { acts: false, line }).into_iter().collect()
}

/// A title in the words of the prompt, and a branch.
fn title(subject: &str) -> Option<String> {
    let words = subject.split_whitespace().take(5).collect::<Vec<_>>().join(" ");
    let branch = words.to_lowercase();
    let branch = branch.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let mut branch = branch.collect::<Vec<_>>().join("-");
    branch.truncate(40);
    let branch = Some(branch.trim_end_matches('-')).filter(|branch| !branch.is_empty()).unwrap_or("update");
    let answer = json!({ "title": format!("Echo: {words}"), "needsRefinement": false, "branch": branch });
    (!words.is_empty()).then(|| answer.to_string())
}

/// What a pass over the memory of a mochi is to answer, which a JSON string of its prompt says.
pub fn passed(prompt: &str) -> Option<String> {
    const PASS: &str = "\"/pass ";
    let quoted = |(at, _)| serde_json::Deserializer::from_str(&prompt[at..]).into_iter::<String>().next()?.ok();
    let text = prompt.match_indices(PASS).filter_map(quoted).last()?;
    let mut before = ' ';
    let is_said = |letter: &char| mem::replace(&mut before, *letter) == '~' || *letter != '~';
    Some(text["/pass ".len()..].chars().filter(is_said).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bracket_is_a_directive_wherever_it_stands() {
        let told = |prompt: &str| steps(prompt).into_iter().map(|step| (step.acts, step.line)).collect::<Vec<_>>();
        let acts = |line: &str| (true, line.to_string());
        let says = |line: &str| (false, line.to_string());
        assert_eq!(told("one\n/tool a [tool]\ntwo\n"), [says("one\n"), acts("/tool a [tool]"), says("two\n")]);
        assert_eq!(told("/tmp/a.txt\n/toolbox"), [says("/tmp/a.txt\n/toolbox")], "only what it knows is a directive");
        assert_eq!(
            told("go [tool:40][error] on [toolbox] [sleep] [tool:x]"),
            [says("go "), acts("/call 40"), acts("/fail echo error requested"), says(" on [toolbox] [sleep] [tool:x]")]
        );
        assert_eq!(told("[spawn:echo a;\necho b]"), [acts("/shell echo a;\necho b")]);
        assert_eq!(told("a question: \"question\""), [says("a "), acts("/choose"), says(": \"question\"")]);
        assert_eq!(told("questions[question]"), [says("questions"), acts("/choose")]);
        assert_eq!(told("\"/ask me\\nnow\"\n\"two\""), [acts("/ask me"), says("now\ntwo")]);
        let past = "<recent-history>\n/ask me\n[tool]\n</recent-history>\n";
        assert_eq!(told(&format!("{past}[tool]")), [says(past), acts("/call")], "what was done is not done again");
    }
}
