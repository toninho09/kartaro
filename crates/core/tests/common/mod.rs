//! Helpers that many test files use.

use std::time::Duration;

/// Waits until the clock of the board is in a later second. The board saves its times in seconds.
pub fn next_second() {
    let start = kartaro_core::now();
    while kartaro_core::now() <= start {
        std::thread::sleep(Duration::from_millis(5));
    }
}
