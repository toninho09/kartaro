//! Sounds with `canberra-gtk-play`.

use crate::sound::SoundEvent;

/// Plays a system sound. Without `canberra-gtk-play` there is no sound (G-95).
pub fn play(event: SoundEvent) {
    let id = match event {
        SoundEvent::Question => "message",
        SoundEvent::Review => "complete",
        SoundEvent::Lease => "dialog-warning",
    };
    // The thread waits for the end, so the process does not stay as a zombie.
    std::thread::spawn(move || std::process::Command::new("canberra-gtk-play").args(["-i", id]).output());
}
