//! What becomes of a council, from what happened to it. Nothing here reads the journal, nor writes to it.

use api::{
    ThreadId, Time,
    council::{Council, Status},
};
use std::time::Duration;

/// What the core does once the row of the council says that it is so.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Has this member review.
    Ask(usize),
    /// Ends whatever still goes on in the conversation of a member.
    Stop(ThreadId),
    /// The same, unless a person asked for it there.
    Tidy(ThreadId),
    /// Gives the answers of the round, which began then, to whoever asked for them.
    Tell(Time),
}

/// The next round begins: every member is asked, those that missed the last one too.
pub fn begin(council: &mut Council, now: Time) -> Vec<Act> {
    council.round += 1;
    council.status = Status::Running;
    council.delivered = false;
    council.round_deadline = Some(now + patience(council));
    council.members.iter_mut().for_each(|member| member.pending = true);
    (0..council.members.len()).map(Act::Ask).collect()
}

/// When the round under way began. What a member did before is not for it.
pub fn since(council: &Council) -> Option<Time> {
    Some(council.round_deadline? - patience(council))
}

fn patience(council: &Council) -> Duration {
    Duration::from_secs(u64::from(council.timeout_minutes) * 60)
}

/// A member is through with the round, and has an answer or none.
pub fn heard(council: &mut Council, at: usize, answered: bool, score: Option<f64>) {
    let (round, member) = (council.round, &mut council.members[at]);
    member.pending = false;
    member.scores.push(score);
    if !answered {
        member.absent.push(round);
    }
}

/// What comes next: a round is over once no member has an answer to come, and what they left running ends with it.
pub fn advance(council: &mut Council) -> Vec<Act> {
    if council.status != Status::Running || council.members.iter().any(|member| member.pending) {
        return vec![];
    }
    let tells = since(council).map(Act::Tell);
    council.status = Status::Waiting;
    council.rounds_done = council.round;
    council.round_deadline = None;
    members(council).map(Act::Tidy).chain(tells).collect()
}

/// Ends the council, and what its members still do.
pub fn stop(council: &mut Council, note: &str, now: Time) -> Vec<Act> {
    let end = match council.status {
        Status::Running => {
            council.status = Status::Stopped;
            council.note = Some(note.into());
            Act::Stop
        }
        Status::Waiting => {
            council.status = Status::Done;
            Act::Tidy
        }
        Status::Done | Status::Stopped | Status::Failed => return vec![],
    };
    council.round_deadline = None;
    council.finished_at = Some(now);
    council.members.iter_mut().for_each(|member| member.pending = false);
    members(council).map(end).collect()
}

fn members(council: &Council) -> impl Iterator<Item = ThreadId> {
    council.members.iter().filter_map(|member| member.thread_id)
}

#[cfg(test)]
mod tests {
    use super::{Act, advance, begin, heard, since, stop};
    use api::{
        CouncilId, ThreadId, Time,
        council::{Council, Member, ReadOnly, Status},
    };

    fn council(members: usize) -> Council {
        let member = |at: usize| Member {
            id: format!("p{}", at + 1),
            name: format!("Model {at}"),
            handle: "Model".into(),
            provider_id: "echo".into(),
            model: "one".into(),
            effort: None,
            role: None,
            thread_id: Some(ThreadId::new()),
            read_only: ReadOnly::Native,
            absent: vec![],
            pending: false,
            scores: vec![],
        };
        Council {
            id: CouncilId::new(),
            legacy: false,
            request: "Is it good?".into(),
            parent_thread_id: ThreadId::new(),
            salon_thread_id: ThreadId::new(),
            round: 0,
            rounds_done: 0,
            status: Status::Waiting,
            members: (0..members).map(member).collect(),
            timeout_minutes: 2,
            note: None,
            delivered: false,
            round_deadline: None,
            warnings: vec![],
            created_at: Time(0),
            updated_at: Time(0),
            finished_at: None,
            version: 0,
        }
    }

    #[test]
    fn a_round_ends_once_and_only_when_every_member_is_through() {
        let mut council = council(2);
        assert_eq!(begin(&mut council, Time(1000)), [Act::Ask(0), Act::Ask(1)]);
        assert_eq!((since(&council), council.round_deadline), (Some(Time(1000)), Some(Time(121_000))));
        assert_eq!(advance(&mut council), []);
        heard(&mut council, 1, true, Some(7.5));
        assert_eq!(advance(&mut council), []);
        heard(&mut council, 0, false, None);
        let threads: Vec<_> = council.members.iter().map(|member| Act::Tidy(member.thread_id.unwrap())).collect();
        assert_eq!(advance(&mut council), [&threads[..], &[Act::Tell(Time(1000))]].concat());
        assert_eq!((council.status, council.rounds_done, council.round_deadline), (Status::Waiting, 1, None));
        assert_eq!(advance(&mut council), []);
        // The one that was absent is asked again.
        assert_eq!(begin(&mut council, Time(9000)), [Act::Ask(0), Act::Ask(1)]);
        (0..2).for_each(|at| heard(&mut council, at, true, Some(9.0)));
        advance(&mut council);
        assert_eq!(council.members[0].absent, [1]);
        let table = "## Council review\n\nRounds: 2\n\n| Delegate | Round 1 | Round 2 |\n| --- | --- | --- |\n\
                     | Model 0 | no score | 9/10 |\n| Model 1 | 7.5/10 | 9/10 |";
        assert_eq!(council.table(), table);
    }

    #[test]
    fn a_council_stops_during_a_round_and_is_done_between_two() {
        for (running, status, note) in [(true, Status::Stopped, Some("Enough.")), (false, Status::Done, None)] {
            let mut council = council(2);
            begin(&mut council, Time(0));
            heard(&mut council, 0, true, Some(3.0));
            if !running {
                heard(&mut council, 1, true, None);
                advance(&mut council);
            }
            let end = if running { Act::Stop } else { Act::Tidy };
            let ends: Vec<_> = council.members.iter().map(|member| end(member.thread_id.unwrap())).collect();
            assert_eq!(stop(&mut council, "Enough.", Time(5)), ends);
            assert_eq!((council.status, council.note.as_deref()), (status, note));
            assert_eq!((council.finished_at, council.rounds_done), (Some(Time(5)), u32::from(!running)));
            assert!(council.members.iter().all(|member| !member.pending));
            assert_eq!((stop(&mut council, "Again.", Time(9)), advance(&mut council)), (vec![], vec![]));
        }
    }
}
