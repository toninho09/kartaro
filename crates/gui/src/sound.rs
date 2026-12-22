//! Sounds: the comparison of two board states and the system sounds (G-42).

use std::collections::HashMap;

use kartaro_core::{HUMAN, Status, TaskState, lease_expired};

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

impl SoundEvent {
    /// The name of the macOS system sound.
    #[cfg(target_os = "macos")]
    pub fn sound_name(self) -> &'static str {
        match self {
            SoundEvent::Question => "Pop",
            SoundEvent::Review => "Glass",
            SoundEvent::Lease => "Blow",
        }
    }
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
            && o.status != t.status
            && t.owner.as_deref().is_some_and(is_agent)
            && !human_moved.contains(&t.reference)
        {
            match t.status {
                Status::AwaitingHuman => events.push(SoundEvent::Question),
                Status::Review => events.push(SoundEvent::Review),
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

/// Plays a system sound. Linux uses `canberra-gtk-play`; without it there is no sound (G-95).
pub fn play(event: SoundEvent) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSSound;
        use objc2_foundation::NSString;
        let name = NSString::from_str(event.sound_name());
        if let Some(sound) = NSSound::soundNamed(&name) {
            sound.play();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let id = match event {
            SoundEvent::Question => "message",
            SoundEvent::Review => "complete",
            SoundEvent::Lease => "dialog-warning",
        };
        // The thread waits for the end, so the process does not stay as a zombie.
        std::thread::spawn(move || std::process::Command::new("canberra-gtk-play").args(["-i", id]).output());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::LEASE_SECS;

    fn state(reference: &str, status: Status, owner: Option<&str>, lease_at: Option<i64>) -> TaskState {
        TaskState { reference: reference.into(), status, owner: owner.map(String::from), lease_at }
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

    #[test]
    #[cfg(target_os = "macos")]
    fn each_event_has_a_system_sound() {
        assert_eq!(SoundEvent::Question.sound_name(), "Pop");
        assert_eq!(SoundEvent::Review.sound_name(), "Glass");
        assert_eq!(SoundEvent::Lease.sound_name(), "Blow");
    }
}
