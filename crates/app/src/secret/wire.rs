//! What a person writes goes to the core by these. The types of the api only read a value: nothing else here writes one.

use api::{
    Callers, Done, Method, ProjectId, ThreadId,
    secrets::{self, CardId, Lifetime, Protected},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub struct Answer;

impl Method for Answer {
    const NAME: &'static str = secrets::Answer::NAME;
    const CALLERS: Callers = secrets::Answer::CALLERS;
    type Params = AnswerParams;
    type Answer = Done;
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub thread_id: ThreadId,
    pub request_id: CardId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Zeroizing<String>>,
    pub lifetime: Lifetime,
    pub declined: bool,
}

pub struct Protect;

impl Method for Protect {
    const NAME: &'static str = secrets::Protect::NAME;
    const CALLERS: Callers = secrets::Protect::CALLERS;
    type Params = ProtectParams;
    type Answer = Protected;
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtectParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub values: Vec<Zeroizing<String>>,
    pub lifetime: Lifetime,
}
