//! Sounds: the comparison of two board states and the system sounds (G-42).
//! Doc: docs/gui/system/platforms.md

use std::collections::HashMap;

use kartaro_core::{HUMAN, Status, TaskState, lease_expired};

pub use crate::platform::sound::play;

/// A sound that the board plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    /// An agent asked a question: the task moved to `awaiting_human`.
    Question,
    /// An agent finished a task: the task moved to `review`.
    Review,
    /// The lease of a task expired (2 h without a signal from the owner agent).
    Lease,
}

fn is_agent(owner: &str) -> bool {
    owner != HUMAN
}

/// The sounds for the change from the state `old` at `old_now` to the state `new` at `now`.
/// It does not sound for a move to `awaiting_human` or `review` that an agent did not do:
/// a task with a human owner, or a task in `human_moved`.
pub fn sound_events(
    old: &[TaskState],
    new: &[TaskState],
    old_now: i64,
    now: i64,
    human_moved: &[String],
) -> Vec<SoundEvent> {
    let old_by: HashMap<&str, &TaskState> = old.iter().map(|t| (t.reference.as_str(), t)).collect();
    let mut events = Vec::new();
    for t in new {
        let old_task = old_by.get(t.reference.as_str()).copied();
        if let Some(o) = old_task
            && (o.status != t.status || o.checking && !t.checking)
            && t.owner.as_deref().is_some_and(is_agent)
            && !human_moved.contains(&t.reference)
        {
            match t.status {
                Status::AwaitingHuman if o.status != t.status => events.push(SoundEvent::Question),
                // The sound waits for the end of the check (P-d20261229-2).
                Status::Review if !t.checking => events.push(SoundEvent::Review),
                _ => {}
            }
        }
        // The lease sound is only for a task in doing, as the warning on the card (P-15).
        if let (Some(owner), Some(lease)) = (t.owner.as_deref(), t.lease_at)
            && t.status == Status::Doing
            && is_agent(owner)
            && lease_expired(lease, now)
            && !old_task.is_some_and(|o| o.lease_at == Some(lease) && lease_expired(lease, old_now))
        {
            events.push(SoundEvent::Lease);
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::LEASE_SECS;

    fn state(reference: &str, status: Status, owner: Option<&str>, lease_at: Option<i64>) -> TaskState {
        TaskState { reference: reference.into(), status, owner: owner.map(String::from), lease_at, checking: false }
    }

    #[test]
    fn the_review_sound_waits_for_the_check() {
        let doing = vec![state("api#1", Status::Doing, Some("claude"), None)];
        let done = vec![state("api#1", Status::Review, Some("claude"), None)];
        let checking = vec![TaskState { checking: true, ..done[0].clone() }];
        assert!(sound_events(&doing, &checking, 0, 0, &[]).is_empty());
        assert_eq!(sound_events(&checking, &done, 0, 0, &[]), vec![SoundEvent::Review]);
        // The failed check sends the card back.
        let todo = vec![state("api#1", Status::Todo, None, None)];
        assert!(sound_events(&checking, &todo, 0, 0, &[]).is_empty());
    }

    #[test]
    fn question_and_review_from_an_agent() {
        let old = vec![state("api#1", Status::Doing, Some("claude"), None)];
        let new = vec![state("api#1", Status::AwaitingHuman, Some("claude"), None)];
        assert_eq!(sound_events(&old, &new, 0, 0, &[]), vec![SoundEvent::Question]);
        let new = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert_eq!(sound_events(&old, &new, 0, 0, &[]), vec![SoundEvent::Review]);
        // A human moved the agent task with the CLI: no sound.
        assert!(sound_events(&old, &new, 0, 0, &["api#1".to_string()]).is_empty());
    }

    #[test]
    fn no_sound_for_a_human_or_without_a_change() {
        let old = vec![state("api#1", Status::Doing, None, None)];
        let new = vec![state("api#1", Status::Review, None, None)];
        assert!(sound_events(&old, &new, 0, 0, &[]).is_empty());
        let old = vec![state("api#1", Status::Doing, Some("human"), None)];
        let new = vec![state("api#1", Status::AwaitingHuman, Some("human"), None)];
        assert!(sound_events(&old, &new, 0, 0, &[]).is_empty());
        let same = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert!(sound_events(&same, &same, 0, 0, &[]).is_empty());
        let gone = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert!(sound_events(&gone, &[], 0, 0, &[]).is_empty());
    }

    #[test]
    fn lease_sounds_when_it_expires_only_once() {
        let lease = 1000;
        let old = vec![state("api#1", Status::Doing, Some("claude"), Some(lease))];
        assert!(sound_events(&old, &old, lease + 100, lease + LEASE_SECS + 1, &[]).contains(&SoundEvent::Lease));
        assert!(sound_events(&old, &old, lease + LEASE_SECS + 1, lease + LEASE_SECS + 2, &[]).is_empty());
        let renewed = vec![state("api#1", Status::Doing, Some("claude"), Some(lease + 500))];
        assert!(sound_events(&old, &renewed, lease + LEASE_SECS + 1, lease + LEASE_SECS + 2, &[]).is_empty());
        let human = vec![state("api#1", Status::Doing, Some("human"), Some(lease))];
        assert!(sound_events(&human, &human, lease + 100, lease + LEASE_SECS + 1, &[]).is_empty());
        // A task in review does not sound when its lease expires.
        let review = vec![state("api#1", Status::Review, Some("claude"), Some(lease))];
        assert!(sound_events(&review, &review, lease + 100, lease + LEASE_SECS + 1, &[]).is_empty());
    }
}
