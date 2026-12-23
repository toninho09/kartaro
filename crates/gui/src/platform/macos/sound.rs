//! The system sounds of macOS.

use objc2_app_kit::NSSound;
use objc2_foundation::NSString;

use crate::sound::SoundEvent;

/// Plays a system sound.
pub fn play(event: SoundEvent) {
    if let Some(sound) = NSSound::soundNamed(&NSString::from_str(sound_name(event))) {
        sound.play();
    }
}

/// The name of the system sound.
fn sound_name(event: SoundEvent) -> &'static str {
    match event {
        SoundEvent::Question => "Pop",
        SoundEvent::Review => "Glass",
        SoundEvent::Lease => "Blow",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_event_has_a_system_sound() {
        assert_eq!(sound_name(SoundEvent::Question), "Pop");
        assert_eq!(sound_name(SoundEvent::Review), "Glass");
        assert_eq!(sound_name(SoundEvent::Lease), "Blow");
    }
}
