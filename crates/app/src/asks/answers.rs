//! What a person answers to a question: what they picked, what they wrote and the files that go with it.

use crate::{
    app::{Order, Shown},
    ask::Ask,
    store::News,
};
use api::{
    composer::{Asset, AssetGet, Named, Queued},
    questions::{Answer, AnswerParams, Question, QuestionAnswer},
};

/// Picks these options, and says nothing else.
pub fn options(asked: &Question, option_ids: Vec<String>) -> Order {
    let answer = QuestionAnswer { option_ids, ..QuestionAnswer::default() };
    Order::Answer(AnswerParams::new(asked.thread_id, asked.id, answer).into())
}

/// Sends an answer of picks alone.
pub fn sends(params: AnswerParams) -> Order {
    let id = params.question_id;
    Order::Ask(Ask::of::<Answer>(params, move |answer| match answer {
        Ok(_) => News::Done,
        Err(problem) => News::NotAnswered(id, None, problem.message),
    }))
}

/// Sends what was in the box of `from` as the answer. All of it goes back there when the core does not take it.
pub fn written(asked: &Question, option_ids: Vec<String>, from: Shown, given: Queued) -> Order {
    let text = (!given.text.is_empty()).then(|| given.text.clone());
    let answer = QuestionAnswer { option_ids, text, ..QuestionAnswer::default() };
    let params = AnswerParams::new(asked.thread_id, asked.id, answer);
    let left = given.attachments.clone();
    gather(params, left, (from, given))
}

/// An answer takes the files themselves, and the box knows their names: each is asked for, then the answer leaves.
fn gather(params: AnswerParams, mut left: Vec<Named>, back: (Shown, Queued)) -> Order {
    let id = params.question_id;
    if left.is_empty() {
        return Order::Ask(Ask::of::<Answer>(params, move |answer| match answer {
            Ok(_) => News::Answered(back.0, back.1.id.clone()),
            Err(problem) => News::NotAnswered(id, Some(back.clone()), problem.message),
        }));
    }
    let next = left.remove(0);
    Order::Ask(Ask::of::<AssetGet>(Asset { asset_id: next.asset_id }, move |file| match file {
        Ok(file) => {
            let mut params = params.clone();
            params.attachments.push(file);
            News::Then(Box::new(gather(params, left.clone(), back.clone())))
        }
        Err(problem) => News::NotAnswered(id, Some(back.clone()), problem.message),
    }))
}
