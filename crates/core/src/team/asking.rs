//! What a child asks, brought to its parent, and what the two write to each other.

use super::{Given, Parent, changed, ends::LONGEST, far, over, post, spawn::is_open};
use crate::{
    asks,
    error::{Error, Result, refuse},
    letters,
    store::{Db, Document, Tx},
    talk,
    timers::{self, Timer},
    turns,
    words::{self, start},
};
use api::{
    RequestId, ThreadId,
    letters::{Letter, LetterStatus, Origin},
    questions::{Question, QuestionAnswer},
    team::{Need, SendParams, answer_form},
    threads::{Asking, Thread},
};
use rusqlite::Row;
use serde_json::json;
use std::time::Duration;

/// A person at the screen answers within this, and the parent hears of nothing.
const PROMPT: Duration = Duration::from_secs(30);
/// How many letters the agents of a team may write in an hour.
const HOURLY: u32 = 100;

fn letter_id(asked: impl std::fmt::Display) -> String {
    format!("question:{asked}")
}

/// An agent asks something. A parent hears of it at once: it may know the answer.
pub fn asked(tx: &mut Tx, question: &Question) -> Result<()> {
    let Some((child, parent)) = pair(tx, question.thread_id)? else { return Ok(()) };
    let id = child.id;
    // Who works for somebody else asks the person here, and costs no turn of theirs. So does the step of a workflow.
    if !Given::of(tx, id)?.is_member() {
        return parent.sees(tx, id);
    }
    let form = form(question);
    let options = question.options.iter().map(|option| json!(option.label).to_string());
    let options = options.collect::<Vec<_>>().join(" | ");
    let options = if options.is_empty() { options } else { format!("\nOptions: {options}") };
    let how = match (question.is_pressing(), question.options.is_empty()) {
        (false, false) => format!(
            "It keeps working meanwhile. boite send {id} \"<option>\" with an option label answers it; any other text \
             reaches it as an ordinary message."
        ),
        (false, true) => {
            format!("It keeps working meanwhile. It reads boite send {id} \"<text>\" as an ordinary message.")
        }
        (true, _) => format!(
            "It is blocked until it gets an answer. Your next boite send {id} \"<answer>\" answers it ({form})."
        ),
    };
    let text = format!(
        "{} ({id}) asks: {}{}\n{how}\nAnswer only if the task and the user's instructions settle it. Otherwise leave it \
         open: the user can open this subagent from its parent's chatbar alert and answer there. Do not ask the user \
         again in the parent conversation.",
        child.title,
        start(&question.text, 2500),
        start(&options, 800),
    );
    let letter = parent.letter(tx, letter_id(question.id), Origin::Question, &child, text)?;
    post(tx, &letter)?;
    parent.sees(tx, id)
}

/// A permission is still open a while after it was asked for: only a person can give it, and the parent may see one.
pub fn permission_waits(tx: &mut Tx, id: RequestId) -> Result<()> {
    let Some(asked) = asks::permission(tx, id)? else { return Ok(()) };
    let Some((child, parent)) = pair(tx, asked.thread_id)? else { return Ok(()) };
    if !Given::of(tx, child.id)?.is_member() {
        return Ok(());
    }
    let about = asked.description.map(|about| format!(": {}", start(&about, 1500))).unwrap_or_default();
    let text = format!(
        "{} ({}) waits for the user's approval to use {}{about}.\nOnly the user can approve it, in that subagent's \
         conversation; tell them if your work depends on it. Your messages reach it once it runs again.",
        child.title, child.id, asked.tool_name
    );
    let letter = parent.letter(tx, letter_id(id), Origin::Question, &child, text)?;
    post(tx, &letter)
}

/// An agent of a team asks for a permission.
pub fn permission(tx: &mut Tx, thread: ThreadId, id: RequestId) -> Result<()> {
    if let Some((_, parent)) = pair(tx, thread)? {
        let at = tx.now + PROMPT;
        timers::set(tx, &Timer::Permission(id), at)?;
        parent.sees(tx, thread)?;
    }
    Ok(())
}

/// Something that was asked is settled, one way or another.
pub fn closed(tx: &mut Tx, thread: ThreadId, asked: impl std::fmt::Display) -> Result<()> {
    if let Some((_, parent)) = pair(tx, thread)? {
        letters::withdraw(tx, &letter_id(asked), "The question closed before it was delivered")?;
        parent.sees(tx, thread)?;
    }
    Ok(())
}

/// A child and its parent.
fn pair(tx: &Tx, child: ThreadId) -> Result<Option<(Thread, Parent)>> {
    let Some(child) = tx.find::<Thread>(child)? else { return Ok(None) };
    Ok(Parent::of(tx, &child)?.map(|parent| (child, parent)))
}

/// The row of a parent names its children that ask something, and counts those that a client cannot see for itself.
pub fn count(tx: &mut Tx, parent: ThreadId) -> Result<()> {
    let sql = "SELECT id, data ->> 'title' FROM threads
                WHERE parent = ?1 AND NOT archived AND data ->> 'openQuestions' > 0 ORDER BY rowid";
    let near = |row: &Row| Ok(Asking { thread_id: row.get(0)?, title: row.get(1)?, machine: None });
    let mut asking = tx.all(sql, [parent], near)?;
    let (working, others) = far::summed(tx, parent)?;
    asking.extend(others);
    let is_news = |row: Thread| row.subagent_questions != asking || row.remote_subagents != working;
    if tx.find::<Thread>(parent)?.is_some_and(is_news) {
        tx.edit(parent, |row: &mut Thread| (row.subagent_questions, row.remote_subagents) = (asking, working))?;
    }
    Ok(())
}

/// A question as the parent of the agent that asks it sees it.
pub fn need(question: &Question) -> Need {
    Need::Question {
        id: question.id.to_string(),
        text: question.text.clone(),
        options: question.options.iter().map(|option| option.label.clone()).collect(),
        allow_text: question.allow_text,
        multiple: question.multiple,
        blocking: question.is_pressing(),
        for_owner: question.is_for_owner(),
    }
}

fn form(question: &Question) -> String {
    answer_form(!question.options.is_empty(), question.allow_text, question.multiple)
}

/// The letter that a request already wrote.
pub fn made(db: &Db, key: &str, text: &str, to: ThreadId) -> Result<Option<Letter>> {
    words::text("text", text, LONGEST, true)?;
    let Some(made) = turns::made::<String>(db, Some(key))? else { return Ok(None) };
    match letters::find(db, &made)? {
        Some(letter) if letter.text == text && letter.to.thread_id == to => letters::sent(db, letter).map(Some),
        _ => refuse!("requestId already used for different content"),
    }
}

/// Refuses what the agents of a team may not write now. Those of this machine may not write to each other without end.
fn may_write(tx: &Tx, root: ThreadId) -> Result<()> {
    is_open(tx, tx.caller, root)?;
    let hour = tx.now - Duration::from_secs(60 * 60);
    let sql = "SELECT count(*) FROM letters WHERE (sender = ?1 OR reader = ?1) AND data ->> 'createdAt' > ?2
                AND data ->> 'origin' IN ('user', 'agent')";
    if tx.one::<u32>(sql, (root, hour))?.unwrap_or_default() >= HOURLY {
        refuse!("delegation hourly message limit reached");
    }
    Ok(())
}

/// A child writes to its parent, or a parent to a child here: an answer, if that child waits for one.
pub fn send(tx: &mut Tx, asked: SendParams) -> Result<Letter> {
    let SendParams { thread_id, to_thread_id, text, request_id } = asked;
    let (text, key) = (text.trim().to_string(), format!("{thread_id}:{request_id}"));
    if let Some(letter) = made(tx, &key, &text, to_thread_id)? {
        return Ok(letter);
    }
    let from = tx.get::<Thread>(thread_id)?;
    let origin = if tx.caller.is_agent() { Origin::Agent } else { Origin::User };
    if let Some(parent @ Parent::Elsewhere(_)) = Parent::of(tx, &from)?.filter(|parent| parent.id() == to_thread_id) {
        if from.archived {
            refuse!("delegation messages require unarchived threads");
        }
        let letter = parent.letter(tx, letters::name(), origin, &from, text)?;
        turns::remember(tx, Some(&key), &letter.id)?;
        post(tx, &letter)?;
        return Ok(letter);
    }
    let Some(to) = tx
        .find::<Thread>(to_thread_id)?
        .filter(|to| from.parent_thread_id == Some(to.id) || to.parent_thread_id == Some(from.id))
    else {
        // `boite` then takes the ordinary way.
        let message = "toThreadId must be this agent's parent or a direct child".into();
        return Err(Error::Because(message, json!({ "field": "toThreadId" })));
    };
    for one in [&from, &to] {
        if one.council_id.is_some() || super::council(tx, one.id)?.is_some() {
            refuse!("a member of a council reads only what its rounds say, and answers there");
        }
    }
    let is_to_child = to.parent_thread_id == Some(from.id);
    if from.archived || to.archived && !(is_to_child && over::back(tx, to.id)?) {
        refuse!("delegation messages require unarchived threads");
    }
    let root = from.parent_thread_id.unwrap_or(from.id);
    may_write(tx, root)?;
    let letter = letters::of_team(tx, letters::name(), origin, &from, &to, text)?;
    turns::remember(tx, Some(&key), &letter.id)?;
    let letter = if is_to_child {
        give(tx, to.id, letter)?
    } else {
        post(tx, &letter)?;
        letters::sent(tx, letter)?
    };
    changed(tx, root);
    Ok(letter)
}

/// Gives a child what its parent wrote: the answer to what it asks, or a letter.
pub fn give(tx: &mut Tx, child: ThreadId, mut letter: Letter) -> Result<Letter> {
    if let Some((question, answer)) = reply(&asks::questions(tx, Some(child))?, &letter.text)? {
        letter.status = LetterStatus::Delivered;
        letter.answered = Some(question.to_string());
        asks::answer(tx, question, Some(answer))?;
    }
    // Its other letters wake it again too, unless a person chose otherwise.
    talk::resumed(tx, child)?;
    post(tx, &letter)?;
    letters::sent(tx, letter)
}

/// What the words of a parent do to the questions of its child. One that blocks takes them as its answer, or refuses
/// them; one that does not takes only its own options, as the child goes on and may be told anything. What its own tool
/// asks comes before a command that waits, which may be in the background by then.
fn reply(questions: &[Question], text: &str) -> Result<Option<(api::QuestionId, QuestionAnswer)>> {
    let holds = questions.iter().find(|question| question.r#async != Some(true));
    if let Some(question) = holds.or_else(|| questions.iter().find(|question| question.is_pressing())) {
        let Some(answer) = answer(question, text) else {
            let labels = question.options.iter().map(|option| json!(option.label).to_string());
            refuse!(
                "text: the subagent's question takes {}: {}",
                form(question),
                labels.collect::<Vec<_>>().join(", ")
            );
        };
        return Ok(Some((question.id, answer)));
    }
    // What becomes of a setting is for a person to say.
    let open = questions.iter().filter(|question| !question.is_for_owner());
    let named = open.filter_map(|question| Some((question.id, answer(question, text)?)));
    Ok(named.into_iter().find(|(_, answer)| !answer.option_ids.is_empty()))
}

/// An option by its label, several where the question takes several, else free words where it takes some.
fn answer(question: &Question, text: &str) -> Option<QuestionAnswer> {
    let named = |label: &str| {
        let label = label.trim().to_lowercase();
        question.options.iter().find(|option| option.label.trim().to_lowercase() == label).map(|it| it.id.clone())
    };
    let whole = named(text).map(|id| vec![id]);
    let several = || {
        let mut ids: Vec<_> =
            text.split(',').filter(|part| !part.trim().is_empty()).map(named).collect::<Option<_>>()?;
        ids.dedup();
        Some(ids).filter(|ids| question.multiple && !ids.is_empty())
    };
    let option_ids = whole.or_else(several);
    let chosen = option_ids.map(|option_ids| QuestionAnswer { option_ids, ..QuestionAnswer::default() });
    let words = || QuestionAnswer { text: Some(text.into()), ..QuestionAnswer::default() };
    chosen.or_else(|| question.allow_text.then(words))
}

#[cfg(test)]
mod tests {
    use super::reply;
    use api::questions::Question;
    use serde_json::{from_value, json};

    #[test]
    fn the_words_of_a_parent_answer_or_do_not() {
        let question = |blocks: bool, allow_text: bool, multiple: bool| -> Vec<Question> {
            let labels = ["Red", "Dark blue"].iter().enumerate();
            let options: Vec<_> = labels.map(|(id, label)| json!({ "id": id.to_string(), "label": label })).collect();
            vec![
                from_value(json!({
                    "id": api::QuestionId::new(), "threadId": api::ThreadId::new(), "turnId": api::TurnId::new(),
                    "text": "Which?", "options": options, "allowText": allow_text, "multiple": multiple,
                    "async": !blocks, "createdAt": 0,
                }))
                .unwrap(),
            ]
        };
        for (blocks, words, multiple, text, expected) in [
            (true, true, false, "dark BLUE", Some(vec!["1"])),
            (true, true, false, "green", Some(vec![])),
            (true, false, true, "red, dark blue", Some(vec!["0", "1"])),
            (true, false, false, "red, dark blue", None),
            (false, true, false, "Red", Some(vec!["0"])),
        ] {
            let given = reply(&question(blocks, words, multiple), text).ok().flatten();
            assert_eq!(
                given.map(|(_, answer)| answer.option_ids),
                expected.map(|ids| ids.iter().map(|id| id.to_string()).collect()),
                "{text}"
            );
        }
        assert!(reply(&question(false, true, false), "carry on").unwrap().is_none());
        let [mut open, holding] = [false, true].map(|blocks| question(blocks, true, false).remove(0));
        open.pressing = Some(true);
        let (first, last) = (open.id, holding.id);
        let answered = |open: &[Question]| reply(open, "carry on").unwrap().map(|(id, _)| id);
        assert_eq!((answered(&[open.clone()]), answered(&[open, holding])), (Some(first), Some(last)));
    }
}
