//! The system sounds of Windows.

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

use super::wide;
use crate::sound::SoundEvent;

/// Plays a system sound. The user can change or remove it in the sound settings of Windows.
pub fn play(event: SoundEvent) {
    let name = wide(sound_name(event));
    // SAFETY: the name ends with a zero. An alias needs no module.
    unsafe { PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}

/// The name of the event in the sound settings of Windows.
fn sound_name(event: SoundEvent) -> &'static str {
    match event {
        SoundEvent::Question => "Notification.IM",
        SoundEvent::Review => "Notification.Default",
        SoundEvent::Lease => "SystemExclamation",
    }
}
