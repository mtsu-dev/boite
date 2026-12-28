//! How long a turn worked, in words: without the time it stood on the person, and with what the turns before it had
//! worked on the same request.

use super::Scene;
use crate::{texts::Text, words::Words};
use api::{
    Time,
    turns::{Operation, Turn, TurnStatus},
};

const WAITED: Text = Text("waited {} for you", "vous a attendu {}");
const ALONE: Text = Text("This reply alone: {}", "Cette réponse seule : {}");
const SHARE: Text = Text("this reply {}", "cette réponse {}");
/// Less than this is not worth a word.
const LEAST: u64 = 1000;

/// How long a turn stood on the person. Of the one that runs, only the row of its conversation may say so yet.
pub(super) fn stood(scene: &Scene, turn: &Turn) -> u64 {
    let row = scene.store.thread(turn.thread_id).filter(|_| turn.finished_at.is_none());
    turn.waited.max(row.and_then(|row| row.waited)).unwrap_or_default()
}

/// How long the request of a turn had been worked on before it, when that is worth a word.
pub(super) fn before(scene: &Scene, turn: &Turn) -> Option<u64> {
    let of_request = turn.execution.operation != Some(Operation::Compact);
    Some(scene.shapes.before_turn(turn.id)).filter(|before| of_request && *before >= LEAST)
}

fn own(scene: &Scene, turn: &Turn) -> Option<u64> {
    let to = turn.finished_at.unwrap_or_else(Time::now);
    let took = u64::try_from(to.0 - turn.started_at?.0).unwrap_or_default();
    Some(took.saturating_sub(stood(scene, turn)))
}

fn lasted(words: &Words, time: u64) -> String {
    words.lasted(time as f32 / 1000.0)
}

/// How long a turn that is over worked: in total when it went on with a request.
pub(super) fn worked(scene: &Scene, turn: &Turn) -> Option<String> {
    let (words, before) = (scene.set.words, before(scene, turn));
    let seconds = (own(scene, turn)? + before.unwrap_or_default()) as f32 / 1000.0;
    let is_total = before.is_some() && turn.status != TurnStatus::Stopped;
    Some(if is_total { words.worked_in_all(seconds) } else { words.worked(turn.status, seconds) })
}

/// The part of a turn in the total that its line says, in a sentence.
pub(super) fn alone(scene: &Scene, turn: &Turn) -> Option<String> {
    before(scene, turn).and(own(scene, turn)).map(|own| scene.set.words.fill(ALONE, lasted(scene.set.words, own)))
}

/// The same beside the total.
pub(super) fn share(scene: &Scene, turn: &Turn) -> Option<String> {
    before(scene, turn).and(own(scene, turn)).map(|own| scene.set.words.fill(SHARE, lasted(scene.set.words, own)))
}

/// How long it stood on the person, once it is worth a word.
pub(super) fn waited(scene: &Scene, turn: &Turn) -> Option<String> {
    let stood = Some(stood(scene, turn)).filter(|stood| *stood >= LEAST)?;
    Some(scene.set.words.fill(WAITED, lasted(scene.set.words, stood)))
}

#[cfg(test)]
mod tests {
    use super::super::{
        opener::at_work,
        talk::{Talk, painted, text},
    };
    use crate::{sheet::Sheet, store::Conversation};
    use api::Time;
    use serde_json::{Value, json};

    const MINUTE: i64 = 60_000;

    /// A turn that worked for two minutes, and one that goes on since three and a half.
    fn two(operation: Option<&str>, more: &Value) -> Conversation {
        let began = Time::now().0 - 7 * MINUTE / 2;
        let first = json!({ "startedAt": began - 2 * MINUTE, "finishedAt": began });
        let mut second = json!({ "status": "running", "startedAt": began, "finishedAt": null });
        for (key, value) in more.as_object().unwrap() {
            second[key] = value.clone();
        }
        let talk = Talk::default().turn("a", None, &first).says("a", "assistant", began, &[text("I wait.")]);
        talk.turn("b", operation, &second).says("b", "system", began, &[text("It is over.")]).open()
    }

    fn line(open: &Conversation) -> Vec<String> {
        painted(open, |scene| {
            let mut sheet = Sheet::default();
            at_work(scene, None, &mut sheet);
            sheet
        })
    }

    #[test]
    fn a_turn_that_goes_on_with_a_request_counts_from_its_first_one() {
        let total = line(&two(Some("background"), &json!({})));
        assert!(total.iter().any(|said| said.starts_with("5m")) && total.contains(&"in total".into()), "{total:?}");
        let own = line(&two(None, &json!({})));
        assert!(own.iter().any(|said| said.starts_with("3m")) && !own.contains(&"in total".into()), "{own:?}");
    }

    #[test]
    fn the_time_a_turn_stood_on_the_person_is_not_on_its_clock() {
        let said = line(&two(None, &json!({ "waited": 2 * MINUTE })));
        assert!(said.iter().any(|said| said.starts_with("1m")), "{said:?}");
        assert!(said.iter().any(|said| said.contains("waited 2m") && said.ends_with("for you")), "{said:?}");
    }
}
