//! What a conversation is up to, beside what is said in it: the goal or the loop it goes on with by itself, the agent's
//! own to-do list, and what a person might ask next.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, ThreadId, Time, TurnId,
    call::{events, methods},
    is_false,
    messages::Attachment,
    none,
    rules::given,
    threads::{Task, ThreadParams},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    pub goal: Option<Goal>,
    pub r#loop: Option<Loop>,
    pub tasks: Vec<Task>,
    /// All of it was done when the person asked for something else.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tasks_dismissed: bool,
}

impl Activity {
    pub fn course(&mut self, kind: ActivityKind) -> Option<&mut Course> {
        match kind {
            ActivityKind::Goal => self.goal.as_mut().map(|goal| &mut goal.course),
            ActivityKind::Loop => self.r#loop.as_mut().map(|it| &mut it.course),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Goal,
    Loop,
}

/// Which turn of a goal or a loop a turn is, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityTurn {
    pub kind: ActivityKind,
    pub iteration: u32,
}

/// Something to reach, however many turns it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub objective: String,
    #[serde(flatten)]
    pub course: Course,
    /// It was reached before the person asked for something else.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dismissed: bool,
    /// Its agent waits for the person, whose next prompt sets it going again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocked: bool,
    /// It was one that other agents reviewed, from a Boite that had those: it can only be read, completed or removed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub retired: bool,
}

/// The same prompt, time after time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loop {
    pub prompt: String,
    /// From the end of one to the start of the next.
    pub interval_ms: u64,
    pub max_iterations: Option<u32>,
    #[serde(flatten)]
    pub course: Course,
    pub next_run_at: Option<Time>,
    /// The last ones, oldest first.
    pub history: Vec<Iteration>,
}

/// How far a goal or a loop has come.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Course {
    pub status: CourseStatus,
    /// How many turns it has started.
    pub iterations: u32,
    /// Why it is paused, when no person wanted it to be.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CourseStatus {
    Active,
    Paused,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Iteration {
    pub iteration: u32,
    pub turn_id: TurnId,
    pub status: IterationStatus,
    pub summary: String,
    pub started_at: Time,
    pub finished_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IterationStatus {
    Running,
    Done,
    Error,
    Stopped,
}

/// What a row says of a goal and a loop that a person can pause or resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    #[serde(default, skip_serializing_if = "none")]
    pub goal: Option<CourseStatus>,
    #[serde(default, skip_serializing_if = "none")]
    pub r#loop: Option<CourseStatus>,
}

/// What the agent thinks the person will say next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// The turn it follows.
    pub turn_id: TurnId,
    pub text: String,
    pub at: Time,
}

methods! {
    SetActivity = "threads.activity.set" (SetActivityParams) -> Activity, DEVICE;
    ControlActivity = "threads.activity.control" (ControlParams) -> Activity, DEVICE;
    TasksGet = "threads.tasks.get" (ThreadParams) -> Vec<Task>, AGENT;
    TasksSet = "threads.tasks.set" (TasksParams) -> Activity, AGENT;
    TasksChange = "threads.tasks.change" (ChangeParams) -> Activity, AGENT;
}

/// `null` removes what an absent field leaves alone.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetActivityParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub goal: Option<Option<NewGoal>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub r#loop: Option<Option<NewLoop>>,
    /// Told with the first turn.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewGoal {
    pub objective: String,
    #[serde(default)]
    pub only_if_missing: bool,
    /// Others were to say when it is reached: older apps still ask for that, and nothing does it any more.
    #[serde(default, skip_serializing_if = "is_false")]
    pub review: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewLoop {
    pub prompt: String,
    pub interval_ms: u64,
    #[serde(default)]
    pub max_iterations: Option<u32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlParams {
    pub thread_id: ThreadId,
    pub kind: ActivityKind,
    pub action: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Pause,
    Resume,
    Remove,
    /// Only a goal: a person finds it reached.
    Complete,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksParams {
    pub thread_id: ThreadId,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeParams {
    pub thread_id: ThreadId,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Change {
    Add { text: String },
    Start { id: String },
    Done { id: String },
    Remove { id: String },
    Clear,
}

events! {
    ActivityChanged = "thread.activity", |event| Watchers(event.thread_id), DEVICE | AGENT;
    SuggestionChanged = "thread.suggestion", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityChanged {
    pub thread_id: ThreadId,
    pub activity: Activity,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionChanged {
    pub thread_id: ThreadId,
    pub suggestion: Option<Suggestion>,
}

/// What a prompt asks for when it is `/goal <objective>` or `/loop <pace> <prompt>`.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Goal(NewGoal),
    Loop(NewLoop),
}

impl Typed {
    /// Nothing for any other prompt, and why for one of these that lacks something.
    pub fn read(said: &str) -> Option<Result<Self, &'static str>> {
        let said = said.trim().strip_prefix('/')?;
        let (name, body) = said.split_once(char::is_whitespace).unwrap_or((said, ""));
        let body = body.trim();
        Some(match name {
            "goal" if body.is_empty() => Err("Say what is to be reached: /goal every test passes"),
            "goal" => Ok(Self::Goal(NewGoal { objective: body.into(), ..NewGoal::default() })),
            "goal2" | "goal-reviewed" => Err("Reviewed goals were removed. Use /goal followed by an objective."),
            "loop" => paced(body).map(Self::Loop).ok_or("Say how often, then what: /loop 5m look at the checks"),
            _ => return None,
        })
    }
}

/// `5m look`, `3x look`, `3 times look` and `look 3 times`.
fn paced(said: &str) -> Option<NewLoop> {
    let (first, rest) = said.split_once(char::is_whitespace)?;
    let new = |prompt: &str, interval_ms, max_iterations| {
        Some(NewLoop { prompt: prompt.trim().into(), interval_ms, max_iterations })
    };
    let number = |text: &str| text.parse::<f64>().ok().filter(|_| text.starts_with(|it: char| it.is_ascii_digit()));
    let every = [('s', 1000.0), ('m', 60_000.0), ('h', 3_600_000.0)];
    let every = every.into_iter().find_map(|(unit, ms)| Some(number(first.strip_suffix(unit)?)? * ms));
    if let Some(every) = every {
        return new(rest, every.round() as u64, None);
    }

    let count = |text: &str| text.parse::<u32>().ok();
    let is_times = |word: &str| {
        let words = ["iteration", "iterations", "it\u{e9}ration", "it\u{e9}rations", "fois", "times"];
        words.contains(&&*word.to_lowercase())
    };
    if let Some(times) = first.strip_suffix(['x', 'X']).and_then(count) {
        return new(rest, 0, Some(times));
    }
    if let Some(times) = count(first) {
        let named = rest.trim_start().split_once(char::is_whitespace).filter(|(word, _)| is_times(word));
        return new(named.map_or(rest, |(_, rest)| rest), 0, Some(times));
    }
    let words = said.split_whitespace().map(|word| word.trim_matches(|it: char| !it.is_alphanumeric()));
    let words = words.collect::<Vec<_>>();
    let times = words.windows(2).find_map(|pair| count(pair[0]).filter(|_| is_times(pair[1])))?;
    new(said, 0, Some(times))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_and_a_loop_are_read_as_they_are_typed() {
        let pace = |said: &str| match Typed::read(said) {
            Some(Ok(Typed::Loop(NewLoop { prompt, interval_ms, max_iterations }))) => {
                Some((prompt, interval_ms, max_iterations))
            }
            _ => None,
        };
        for (said, prompt, interval_ms, times) in [
            ("/loop 5m look", "look", 300_000, None),
            (" /loop  1.5s\nlook twice ", "look twice", 1_500, None),
            ("/loop 3x look", "look", 0, Some(3)),
            ("/loop 3 look", "look", 0, Some(3)),
            ("/loop 3 times  look", "look", 0, Some(3)),
            ("/loop 4 It\u{e9}rations look", "look", 0, Some(4)),
            ("/loop look (12 fois)", "look (12 fois)", 0, Some(12)),
        ] {
            assert_eq!(pace(said), Some((prompt.into(), interval_ms, times)), "{said}");
        }
        for lacking in ["/loop", "/loop 5m", "/loop look", "/loop infs look", "/goal", "/goal2 win"] {
            assert!(matches!(Typed::read(lacking), Some(Err(_))), "{lacking}");
        }
        for other in ["/goals win", "see /goal", "goal", "/", ""] {
            assert_eq!(Typed::read(other), None, "{other}");
        }
        let goal = NewGoal { objective: "win\nthe race".into(), ..NewGoal::default() };
        assert_eq!(Typed::read("/goal\twin\nthe race\n"), Some(Ok(Typed::Goal(goal))));
    }
}
