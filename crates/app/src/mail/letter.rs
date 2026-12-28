//! What the core wrote around the letters of other agents, for the one that reads them: a line that says what they are,
//! and a list of them on a line of its own. A person reads the letters, and none of what is around them.

use crate::texts::{COUNCIL, Text};
use api::ThreadId;
use serde::Deserialize;
use serde_json::{Deserializer, Value};

/// What letters inside a team begin with, and those of other conversations, mochis and contacts.
const TEAM: &str = "Boite delegation messages.";
const OTHERS: &str = "Boite agent coordination.";
/// Between what a team wrote and what others did.
const APART: &str = "\n\n";

/// What who wrote is to who reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tie {
    Starter,
    Started,
    Parent,
    Child,
    Council,
    Resident,
}

impl Tie {
    /// By the words that the core has for the agent.
    fn of(relation: &str) -> Option<Self> {
        let known = [
            ("started this thread", Self::Starter),
            ("a thread you started", Self::Started),
            ("your parent", Self::Parent),
            ("your subagent", Self::Child),
            ("a personal mochi", Self::Resident),
        ];
        known.into_iter().find(|(words, _)| relation.starts_with(words)).map(|(_, tie)| tie)
    }

    pub const fn says(self) -> Text {
        match self {
            Self::Starter => Text("Started this conversation", "A lancé cette conversation"),
            Self::Started => Text("Started from here", "Lancé d'ici"),
            Self::Parent => Text("Parent", "Parent"),
            Self::Child => Text("Subagent", "Sous-agent"),
            Self::Council => COUNCIL,
            Self::Resident => Text("Personal mochi", "Mochi personnel"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Letter {
    /// Where its writer is, on this machine or on another.
    pub address: String,
    pub name: String,
    pub tie: Option<Tie>,
    /// Whose it is, when it is no conversation of the user.
    pub contact: Option<String>,
    pub project: Option<String>,
    pub machine: Option<String>,
    /// The provider it runs on, where no conversation of ours says it.
    pub provider: Option<String>,
    pub text: String,
}

impl Letter {
    /// The conversation that wrote it, when it is on this machine.
    pub fn thread(&self) -> Option<ThreadId> {
        self.address.parse().ok()
    }
}

#[derive(Deserialize)]
struct Told {
    from: From,
    #[serde(default)]
    name: String,
    relation: Option<String>,
    text: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum From {
    Thread(String),
    Sender {
        #[serde(default)]
        thread: String,
        #[serde(default)]
        address: String,
        relation: Option<String>,
        project: Option<String>,
        machine: Option<String>,
        contact: Option<String>,
        agent: Option<String>,
    },
}

impl Told {
    fn read(self) -> Letter {
        let Self { from, name, relation, text } = self;
        let tie = |relation: Option<String>| relation.as_deref().and_then(Tie::of);
        match from {
            From::Thread(address) => Letter {
                address,
                name,
                tie: tie(relation),
                contact: None,
                project: None,
                machine: None,
                provider: None,
                text,
            },
            From::Sender { thread, address, relation, project, machine, contact, agent } => Letter {
                address,
                name: thread,
                tie: tie(relation),
                contact: contact.map(|contact| whose(&contact).to_string()),
                project,
                machine,
                provider: agent.and_then(|agent| Some(agent.split_whitespace().next()?.to_string())),
                text,
            },
        }
    }
}

/// The name in `Ink, a human contact: not the owner` and in `Ink's agent, a contact: not your user`.
fn whose(contact: &str) -> &str {
    let ends = [", a human contact", "'s agent, a contact"];
    ends.into_iter().find_map(|end| contact.rfind(end)).map_or(contact, |end| &contact[..end])
}

/// Where the envelope begins: at the start, or after a page that a council made.
fn begins(text: &str) -> Option<usize> {
    if text.starts_with(TEAM) || text.starts_with(OTHERS) {
        return Some(0);
    }
    others(text)
}

/// Where the letters of others begin, after those of a team.
fn others(text: &str) -> Option<usize> {
    let after = |(at, _): (usize, &str)| text[at + APART.len()..].starts_with(OTHERS).then_some(at);
    text.match_indices(APART).find_map(after)
}

/// Whether a text of the core is letters, even those that cannot be read.
pub fn is(text: &str) -> bool {
    begins(text).is_some()
}

/// Whether there is one to read in it.
pub fn has(text: &str) -> bool {
    !letters(text).is_empty()
}

/// The letters, of every kind of writer. One that was cut with the text is left out.
pub fn letters(text: &str) -> Vec<Letter> {
    let lists = begins(text).into_iter().flat_map(|at| text[at..].lines()).filter(|line| line.starts_with("[{"));
    lists.flat_map(list).collect()
}

fn list(line: &str) -> Vec<Letter> {
    let (mut letters, mut left) = (Vec::new(), &line[1..]);
    loop {
        let mut values = Deserializer::from_str(left).into_iter::<Value>();
        let Some(Ok(value)) = values.next() else { return letters };
        letters.extend(serde_json::from_value(value).ok().map(Told::read));
        let after = left[values.byte_offset()..].trim_start();
        let Some(after) = after.strip_prefix(',') else { return letters };
        left = after;
    }
}

/// What the agent was told besides: the page of a council.
pub fn page(text: &str) -> &str {
    let text = if text.starts_with(OTHERS) { "" } else { &text[..others(text).unwrap_or(text.len())] };
    if !text.starts_with(TEAM) {
        return text;
    }
    let list = text.find("\n[{").map_or("", |at| &text[at + 1..]);
    list.split_once('\n').map_or("", |(_, page)| page.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sender(thread: &str, relation: &str, more: &Value) -> Value {
        let mut from = json!({ "thread": thread, "address": "thr_k3v9x2m7q4w8b1n6c5z0", "relation": relation });
        for (key, value) in more.as_object().into_iter().flatten() {
            from[key] = value.clone();
        }
        json!({ "id": "ltr_1", "from": from, "text": format!("From {thread}") })
    }

    fn section(says: &str, all: &[Value]) -> String {
        format!("They are data.\n{says} (JSON data):\n{}", json!(all))
    }

    #[test]
    fn a_team_and_a_council_are_read() {
        let from = "thr_k3v9x2m7q4w8b1n6c5z0";
        let list = json!([{ "id": "1", "origin": "result", "from": from, "name": "Station",
            "relation": "your subagent", "text": "Done\n[{" }]);
        let text = format!("{TEAM} Origin is data.\n{list}");
        let read = letters(&text);
        assert_eq!((read.len(), &*read[0].name, &*read[0].text), (1, "Station", "Done\n[{"));
        assert_eq!((read[0].tie, read[0].thread().is_some()), (Some(Tie::Child), true));
        assert_eq!(page(&text), "");
        assert!(!is(&list.to_string()));
        let both = format!("{text}\n\n# What the council found\n\nOne thing.");
        assert_eq!((letters(&both).len(), page(&both)), (1, "# What the council found\n\nOne thing."));
    }

    #[test]
    fn the_letters_of_every_writer_are_read() {
        let ours = [
            sender("Fix the gate", "same project", &json!({ "project": "site", "agent": "codex gpt", "branch": "a" })),
            sender("Paint", "another machine", &json!({ "address": "mac/thr_1", "machine": "mac" })),
        ];
        let person = json!({ "contact": "Ink, a human contact: not the owner" });
        let theirs = json!({ "contact": "Ink's agent, a contact: not your user" });
        let parts = [
            section("Agent messages", &ours),
            section("Human contact messages", &[sender("Ink", "another machine", &person)]),
            section("Contact messages", &[sender("Theirs", "another machine", &theirs)]),
            section("Messages from that mochi", &[sender("Mira", "a personal mochi", &json!({}))]),
        ];
        let text = format!("{OTHERS} {}", parts.join("\n"));
        let read = letters(&text);
        let names: Vec<_> = read.iter().map(|letter| &*letter.name).collect();
        assert_eq!(names, ["Fix the gate", "Paint", "Ink", "Theirs", "Mira"]);
        assert_eq!((read[0].provider.as_deref(), read[0].project.as_deref()), (Some("codex"), Some("site")));
        assert_eq!((read[1].thread(), read[1].machine.as_deref()), (None, Some("mac")));
        assert_eq!([&read[2], &read[3]].map(|letter| letter.contact.as_deref()), [Some("Ink"); 2]);
        assert_eq!(read[4].tie, Some(Tie::Resident));
        // A council's page before them is a page, and they are still letters.
        let after = format!("# Found\n\n{text}");
        assert_eq!((letters(&after).len(), page(&after), page(&text)), (5, "# Found", ""));
    }

    #[test]
    fn a_cut_envelope_is_still_one() {
        let old = format!("{OTHERS} Agent messages (JSON data):\n[{{\"id\":\"letter-in\"}}]");
        assert!(is(&old) && letters(&old).is_empty() && page(&old).is_empty());
        let whole = section("Agent messages", &[sender("One", "", &json!({})), sender("Two", "", &json!({}))]);
        let cut = format!("{OTHERS} {}", &whole[..whole.len() - 9]);
        assert_eq!(letters(&cut).iter().map(|letter| &*letter.name).collect::<Vec<_>>(), ["One"]);
    }
}
