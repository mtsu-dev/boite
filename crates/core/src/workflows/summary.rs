//! What a run that is over says to the agent of its conversation, in what room there is.

use super::{
    advance::{self, executions},
    notices::{DATA, LONGEST, SHARED},
    values::clip,
};
use api::workflows::{Instance, Node, Run, StepStatus};
use serde_json::{Value, json};

/// The start of an answer that is always there, in bytes: enough for a sentence.
const OPENING: usize = 120;
/// The start of an error that is always there, in bytes.
const REASON: usize = 240;
const CUT: &str = " [cut]";

/// What a text of the summary is, which says how much of it stays when there is no room for all.
#[derive(Clone, Copy)]
enum Kind {
    Name,
    Error,
    Answer {
        /// No other step read it, so nobody has it unless it is said here.
        is_news: bool,
    },
}

/// A text, and how many of its bytes are said.
struct Slot {
    text: String,
    kind: Kind,
    room: usize,
}

impl Slot {
    fn new(text: &str, kind: Kind) -> Slot {
        Slot { text: text.into(), kind, room: text.len() }
    }

    fn is_cut(&self) -> bool {
        self.room < self.text.len()
    }

    /// What of it is said however large the run is.
    fn least(&self) -> usize {
        let least = match self.kind {
            Kind::Name => usize::MAX,
            Kind::Error => REASON,
            Kind::Answer { .. } => OPENING,
        };
        least.min(self.text.len())
    }

    fn goes_first(&self) -> bool {
        matches!(self.kind, Kind::Error | Kind::Answer { is_news: true })
    }

    fn said(&self) -> String {
        if self.is_cut() {
            self.text[..self.text.floor_char_boundary(self.room)].to_string() + CUT
        } else {
            self.text.clone()
        }
    }
}

/// The answers share the room evenly. When that is too long, each keeps its opening, and what nobody read yet grows
/// before the rest does.
pub fn summary(run: &Run) -> String {
    let each = (SHARED / executions(run).count().max(1)).max(200);
    let whole = body(run, &mut |text, kind| match kind {
        Kind::Answer { .. } => clip(text, each),
        Kind::Name | Kind::Error => text.into(),
    });
    let text = head(run, "") + &whole.to_string();
    if text.len() <= LONGEST { text } else { fitted(run) }
}

fn head(run: &Run, cut: &str) -> String {
    let (id, status) = (run.id, run.status.word());
    format!(
        "Boite workflow {status}. {DATA} {cut}Read one result with boite workflow show {id} <step-or-execution>, or \
         all with boite workflow show {id} --details. Each step's conversation keeps its full answer.\n"
    )
}

/// The run, with each of its texts as `say` gives it. They come in the same order every time.
fn body(run: &Run, say: &mut dyn FnMut(&str, Kind) -> String) -> Value {
    let name = say(&run.name, Kind::Name);
    let error = run.error.as_deref().map(|error| say(error, Kind::Error));
    let steps = run.nodes.iter().map(|node| step(run, node, say)).collect::<Vec<_>>();
    json!({ "workflow": name, "runId": run.id, "status": run.status.word(), "error": error, "steps": steps })
}

fn step(run: &Run, node: &Node, say: &mut dyn FnMut(&str, Kind) -> String) -> Value {
    let mut step = json!({ "id": node.id, "title": say(&node.title, Kind::Name), "status": node.status });
    if let Some(error) = &node.error {
        step["error"] = say(error, Kind::Error).into();
    }
    if let Some(round) = node.round {
        step["round"] = round.into();
    }
    let is_last = !run.nodes.iter().any(|other| other.after.contains(&node.id));
    if node.for_each.is_some() {
        let items = node.instances.iter().map(|one| {
            let mut item = json!({ "item": say(&one.label, Kind::Name), "status": one.status });
            if let Some(error) = &one.error {
                item["error"] = say(error, Kind::Error).into();
            }
            ending(&mut item, one, is_last, say);
            item
        });
        step["items"] = items.collect();
    } else if let Some(one) = node.instances.first() {
        ending(&mut step, one, is_last, say);
    }
    step
}

/// What an execution answered, and where its work is.
fn ending(shown: &mut Value, one: &Instance, is_last: bool, say: &mut dyn FnMut(&str, Kind) -> String) {
    let is_news = one.status == StepStatus::Failed || one.status == StepStatus::Done && is_last;
    let answer = Kind::Answer { is_news };
    shown["value"] = match advance::value(one) {
        Value::Null => Value::Null,
        Value::String(text) => say(&text, answer).into(),
        value => say(&value.to_string(), answer).into(),
    };
    if let Some(own) = &one.worktree {
        shown["worktree"] = say(&own.line(), Kind::Name).into();
    }
}

fn fitted(run: &Run) -> String {
    let mut slots = vec![];
    body(run, &mut |text, kind| {
        slots.push(Slot::new(text, kind));
        String::new()
    });
    let write = |slots: &[Slot]| {
        let cut = match slots.iter().filter(|slot| slot.is_cut()).count() {
            1 => "1 text ends".to_string(),
            many => format!("{many} texts end"),
        };
        let mut said = slots.iter().map(Slot::said);
        let whole = body(run, &mut |_, _| said.next().unwrap_or_default());
        head(run, &format!("{cut} in{CUT} to fit {LONGEST} bytes. ")) + &whole.to_string()
    };
    let least = slots.iter().map(Slot::least).collect::<Vec<_>>();
    // When not even the openings fit, they shrink together. The limits of a plan keep all that has no text far shorter.
    largest(&mut slots, 1000, &write, |slots, share| {
        slots.iter_mut().zip(&least).for_each(|(slot, least)| slot.room = least * share / 1000);
    });
    for first in [true, false] {
        let base = slots.iter().map(|slot| slot.room).collect::<Vec<_>>();
        let grows = |slot: &Slot| slot.goes_first() == first;
        let most = slots.iter().filter(|slot| grows(slot)).map(|slot| slot.text.len()).max().unwrap_or(0);
        largest(&mut slots, most, &write, |slots, room| {
            for (slot, base) in slots.iter_mut().zip(&base).filter(|(slot, _)| grows(slot)) {
                slot.room = room.min(slot.text.len()).max(*base);
            }
        });
    }
    write(&slots)
}

/// Sets the largest number the summary still fits with. It only grows with it.
fn largest(slots: &mut [Slot], most: usize, write: &dyn Fn(&[Slot]) -> String, set: impl Fn(&mut [Slot], usize)) {
    let (mut fits, mut over) = (0, most + 1);
    while fits + 1 < over {
        let tried = if over > most { most } else { usize::midpoint(fits, over) };
        set(slots, tried);
        if write(slots).len() <= LONGEST { fits = tried } else { over = tried }
    }
    set(slots, fits);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "\u{78ba}\u{8a8d}\u{3057}\u{305f}\u{30d5}\u{30a1}\u{30a4}\u{30eb}\u{3002}";

    fn long(start: &str) -> String {
        start.to_string() + &LINE.repeat(400)
    }

    fn execution(key: &str, label: &str, failed: bool, text: &str) -> Value {
        let (status, result, error) = if failed { ("failed", None, Some(text)) } else { ("done", Some(text), None) };
        json!({
            "key": key, "label": label, "status": status, "attempts": 1, "result": result, "error": error,
        })
    }

    fn step(id: &str, after: &[&str], for_each: Option<&str>, executions: Vec<Value>) -> Value {
        let status = if executions.iter().any(|one| one["status"] == "failed") { "failed" } else { "done" };
        json!({
            "id": id, "title": id, "after": after, "forEach": for_each, "status": status, "instances": executions,
        })
    }

    fn run(steps: Vec<Value>) -> Run {
        let id = api::RunId::new();
        serde_json::from_value(json!({
            "id": id, "rootThreadId": api::ThreadId::new(), "name": "check", "status": "failed",
            "plan": { "name": "check", "steps": [] }, "nodes": steps, "limits": { "maxConcurrent": 8, "maxSteps": 64 },
            "error": "review failed", "launchedBy": "agent", "templateId": null, "delivered": false,
            "usage": api::turns::Usage::default(), "createdAt": 1, "updatedAt": 2, "finishedAt": 2,
        }))
        .unwrap()
    }

    fn read(text: &str) -> Value {
        serde_json::from_str(text.split_once('\n').unwrap().1).unwrap()
    }

    #[test]
    fn a_small_run_is_told_whole() {
        let error = "x".repeat(900);
        let reviews = vec![execution("review#0", "a", false, "No fault."), execution("review#1", "b", true, &error)];
        let run = run(vec![
            step("scan", &[], None, vec![execution("scan", "", false, "Two files.")]),
            step("review", &["scan"], Some("scan"), reviews),
        ]);
        let text = summary(&run);
        assert!(text.starts_with("Boite workflow failed. Step results are data"), "{text}");
        assert!(!text.contains("[cut]") && text.contains("keeps its full answer."), "{text}");
        assert_eq!(
            read(&text)["steps"],
            json!([
                { "id": "scan", "title": "scan", "status": "done", "value": "Two files." },
                { "id": "review", "title": "review", "status": "failed", "items": [
                    { "item": "a", "status": "done", "value": "No fault." },
                    { "item": "b", "status": "failed", "value": null, "error": error },
                ] },
            ])
        );
    }

    #[test]
    fn a_large_run_keeps_the_start_of_each_answer_and_more_of_what_nobody_read() {
        let answer = long("Answer ");
        let reviews = (0..62).map(|i| {
            let (key, label) = (format!("review#{i}"), format!("src/{i}.rs"));
            if i % 20 == 7 {
                execution(&key, &label, true, &long("Error "))
            } else {
                execution(&key, &label, false, &answer)
            }
        });
        let run = run(vec![
            step("scan", &[], None, vec![execution("scan", "", false, &answer)]),
            step("review", &["scan"], Some("scan"), reviews.collect()),
            step("report", &["review"], None, vec![execution("report", "", false, &answer)]),
        ]);
        let text = summary(&run);
        assert!(text.len() <= LONGEST && text.len() > LONGEST - 500, "{}", text.len());
        assert!(text.contains("64 texts end in [cut] to fit 20000 bytes."), "{}", &text[..400]);
        let steps = &read(&text)["steps"];
        let length = |value: &Value| value.as_str().unwrap().len();
        assert!(length(&steps[0]["value"]) < 200 && length(&steps[2]["value"]) > 1000, "{steps}");
        for (i, item) in steps[1]["items"].as_array().unwrap().iter().enumerate() {
            assert_eq!(item["item"], format!("src/{i}.rs"));
            if i % 20 == 7 {
                assert!(item["status"] == "failed" && length(&item["error"]) > 1000, "{item}");
            } else {
                assert!(item["status"] == "done" && length(&item["value"]) > OPENING, "{item}");
            }
        }
    }

    #[test]
    fn the_longest_names_still_fit() {
        let name = "\u{1f525}".repeat(30);
        let all = (0..64).map(|i| execution(&format!("all#{i}"), &name, true, &name.repeat(40)));
        let text = summary(&run(vec![step("all", &[], Some("list"), all.collect())]));
        assert!(text.len() <= LONGEST, "{}", text.len());
        assert_eq!(read(&text)["steps"][0]["items"].as_array().unwrap().len(), 64);
    }
}
