//! What a prompt asks of the test agent.

use serde_json::json;
use std::ops::Range;

/// The words in brackets of the TypeScript core's test agent, and the directive that does it. What follows the colon
/// of a bracket goes after the directive.
const BRACKETS: &[(&str, &str)] = &[
    ("sleep", "/pause"),
    ("tool", "/call"),
    ("tool-stream", "/type"),
    ("command", "/build"),
    ("diff", "/show diff"),
    ("doc", "/show doc"),
    ("image", "/show image"),
    ("permission", "/permit"),
    ("permission-file", "/open"),
    ("question", "/choose"),
    ("think", "/think"),
    ("compact", "/compact"),
    ("spawn", "/run"),
    // Whatever it says comes from a process here.
    ("process", "/pause 0"),
    ("flood", "/flood"),
    ("error", "/fail echo error requested"),
    ("notice", "/notice echo notice requested"),
    ("capacity", "/crowded"),
    ("usage-limit", "/limit"),
];
/// The one it also knows without its brackets.
const QUESTION: &str = "question";

/// What a prompt has it do next: a directive, or words to repeat.
#[derive(Debug, PartialEq)]
pub struct Step {
    pub acts: bool,
    pub line: String,
}

/// What it is told, in its order. A subagent has its task as one JSON string, which stands for the lines in it.
pub fn steps(prompt: &str) -> Vec<Step> {
    let (mut steps, mut is_past) = (vec![], false);
    let lines = prompt.lines().flat_map(|line| {
        let text = serde_json::from_str::<String>(line).unwrap_or_else(|_| line.into());
        text.split('\n').map(str::to_string).collect::<Vec<_>>()
    });
    for line in lines {
        // What was said before was done then.
        is_past = (is_past || line == "<conversation-history>") && line != "</conversation-history>";
        if !is_past && line.starts_with('/') {
            steps.push(Step { acts: true, line });
            continue;
        }
        let mut rest = &*line;
        while let Some((place, directive)) = bracket(rest).filter(|_| !is_past) {
            if place.start > 0 {
                steps.push(Step { acts: false, line: rest[..place.start].into() });
            }
            steps.push(Step { acts: true, line: directive });
            rest = &rest[place.end..];
        }
        steps.push(Step { acts: false, line: format!("{rest}\n") });
    }
    steps
}

/// Whether a prompt has the agent give back what is added to its turn, and whether it has it take any.
pub fn hears(prompt: &str) -> (bool, bool) {
    let says = |word: &str| steps(prompt).iter().any(|step| step.acts && step.line == word);
    let deaf = says("/deaf");
    (deaf, deaf || says("/hear") || prompt.lines().any(|line| bracket(line).is_some()))
}

/// The first bracket of a line, and the directive it is.
fn bracket(line: &str) -> Option<(Range<usize>, String)> {
    let found = line.match_indices('[').find_map(|(start, _)| {
        let end = start + line[start..].find(']')?;
        let (name, with) = line[start + 1..end].split_once(':').unwrap_or((&line[start + 1..end], ""));
        let (_, directive) = BRACKETS.iter().find(|(known, _)| *known == name)?;
        Some((start..end + 1, format!("{directive} {with}").trim_end().to_string()))
    });
    // Quoted, it is a value in a letter.
    let is_near = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '"';
    let word = line
        .match_indices(QUESTION)
        .map(|(start, _)| start..start + QUESTION.len())
        .find(|place| !line[..place.start].ends_with(is_near) && !line[place.end..].starts_with(is_near));
    let word = word.map(|place| (place, "/choose".to_string()));
    match (found, word) {
        (Some(found), Some(word)) if word.0.start < found.0.start => Some(word),
        (found, word) => found.or(word),
    }
}

/// The words of a prompt, without what it has to do.
pub fn spoken(steps: &[Step]) -> String {
    steps.iter().filter(|step| !step.acts).map(|step| &*step.line).collect::<String>().trim().into()
}

/// What it answers apart from a conversation: what was meant for this, else an answer or a title made of what it is
/// shown.
pub fn aside(prompt: &str) -> Vec<Step> {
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
        None => title(&spoken(&steps(inside("user").unwrap_or_default()))),
    };
    made.map(|line| Step { acts: false, line }).into_iter().collect()
}

/// A title in the words of the prompt, and a branch.
fn title(subject: &str) -> Option<String> {
    let words = subject.split_whitespace().take(5).collect::<Vec<_>>().join(" ");
    let branch = words.to_lowercase();
    let branch = branch.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let branch = branch.collect::<Vec<_>>().join("-");
    let answer = json!({ "title": format!("Echo: {words}"), "needsRefinement": false, "branch": branch });
    (!words.is_empty()).then(|| answer.to_string())
}

/// What a pass over the memory of a mochi is to answer, which a JSON string of its prompt says.
pub fn passed(prompt: &str) -> Option<String> {
    const PASS: &str = "\"/pass ";
    let quoted = |(at, _)| serde_json::Deserializer::from_str(&prompt[at..]).into_iter::<String>().next()?.ok();
    let text = prompt.match_indices(PASS).filter_map(quoted).last()?;
    Some(text["/pass ".len()..].replace('~', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bracket_is_a_directive_wherever_it_stands() {
        let told = |prompt: &str| steps(prompt).into_iter().map(|step| (step.acts, step.line)).collect::<Vec<_>>();
        let acts = |line: &str| (true, line.to_string());
        let says = |line: &str| (false, line.to_string());
        assert_eq!(told("one\n/tool a [tool]"), [says("one\n"), acts("/tool a [tool]")]);
        assert_eq!(
            told("go [tool:40][error] on [toolbox]"),
            [says("go "), acts("/call 40"), acts("/fail echo error requested"), says(" on [toolbox]\n")]
        );
        assert_eq!(told("a question: \"question\""), [says("a "), acts("/choose"), says(": \"question\"\n")]);
        assert_eq!(told("questions[question]"), [says("questions"), acts("/choose"), says("\n")]);
        let past = "<conversation-history>\n/ask me\n[tool]\n</conversation-history>\n[tool]";
        assert_eq!(told(past).iter().filter(|(acts, _)| *acts).count(), 1, "what was done is not done again");
    }
}
