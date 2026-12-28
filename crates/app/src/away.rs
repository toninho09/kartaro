//! "While you were away" (P-68): the time with no use of the board, and what happened in it. The window and the browser
//! use the same file, so an absence and its "Dismiss" are the same in both.

use std::path::{Path, PathBuf};

use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Digest, DigestItem, Service};
use serde::{Deserialize, Serialize};

pub const TITLE: &str = "While you were away";
/// The lines of one group of the digest.
pub const ITEMS_SHOWN: usize = 8;
/// No key and no mouse for this time (seconds) is an absence.
const AWAY_SECS: i64 = 30 * 60;
/// The time between two writes of the file.
const SAVE_SECS: i64 = 60;

/// `away.json` in the data folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Times {
    /// The last use of the board. 0 = never.
    seen: i64,
    /// The absence whose digest is open: its start and its end.
    period: Option<(i64, i64)>,
}

impl Times {
    /// No file, or a file that is not valid: no absence.
    fn read(file: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
    }

    /// The human uses the board at `now`. `true` when an absence ended.
    fn seen(&mut self, now: i64) -> bool {
        let back = self.seen > 0 && now - self.seen >= AWAY_SECS;
        if back {
            // An absence before "Dismiss" makes the open digest longer.
            let start = self.period.map_or(self.seen, |(start, _)| start);
            self.period = Some((start, now));
        }
        self.seen = now;
        back
    }
}

#[derive(Default)]
pub struct Away {
    times: Times,
    saved_at: i64,
    /// `None`: a screenshot does not write the file.
    file: Option<PathBuf>,
    digest: Digest,
}

impl Away {
    /// Reads the last use of the board.
    pub fn open(home: &Path, write: bool) -> Self {
        let file = home.join("away.json");
        let times = Times::read(&file).unwrap_or_default();
        Self { times, file: write.then_some(file), ..Default::default() }
    }

    /// A key or the mouse on the board. `true` when an absence ended, so the digest can be new.
    pub fn used(&mut self, svc: &Service, now: i64) -> bool {
        if self.times.seen == now {
            return false;
        }
        self.take_file();
        let back = self.times.seen(now);
        // A period with nothing to show does not make the next one longer.
        if back && self.read_digest(svc) && self.digest.is_empty() {
            self.times.period = None;
        }
        if back || now - self.saved_at >= SAVE_SECS {
            self.save();
        }
        back
    }

    /// Reads the digest again: a failure that is solved goes away.
    pub fn reload(&mut self, svc: &Service) {
        self.take_file();
        self.read_digest(svc);
    }

    /// The digest that shows, with the start and the end of the absence.
    pub fn digest(&self) -> Option<(&Digest, i64, i64)> {
        let (from, to) = self.times.period?;
        (!self.digest.is_empty()).then_some((&self.digest, from, to))
    }

    pub fn dismiss(&mut self) {
        self.times.period = None;
        self.digest = Digest::default();
        self.save();
    }

    /// Takes what the other process wrote. Each change of the period goes to the file immediately.
    fn take_file(&mut self) {
        if let Some(other) = self.file.as_deref().and_then(Times::read) {
            self.times = Times { seen: self.times.seen.max(other.seen), period: other.period };
        }
    }

    /// `false` on a read error.
    fn read_digest(&mut self, svc: &Service) -> bool {
        let Some((from, to)) = self.times.period else {
            self.digest = Digest::default();
            return true;
        };
        let Some(digest) = svc.digest(from, to).or_log("read.digest") else { return false };
        self.digest = digest;
        true
    }

    fn save(&mut self) {
        self.saved_at = self.times.seen;
        let Some(file) = &self.file else { return };
        if let Ok(text) = serde_json::to_string(&self.times)
            && let Err(e) = std::fs::write(file, text)
        {
            journal::warn("away.save", "", e.to_string());
        }
    }
}

/// The line above a view that opens the digest.
pub fn line(digest: &Digest) -> String {
    format!("{TITLE}: {}", digest.text())
}

/// The first line of the reason of an item.
pub fn detail(item: &DigestItem) -> &str {
    item.detail.lines().next().unwrap_or_default()
}

/// The text below a group with more items than `ITEMS_SHOWN`.
pub fn more(items: &[DigestItem]) -> Option<String> {
    let more = items.len().saturating_sub(ITEMS_SHOWN);
    (more > 0).then(|| format!("and {more} more"))
}

#[cfg(test)]
mod tests {
    use kartaro_core::{Actor, NewTask, Status, TaskUpdate};

    use super::*;

    #[test]
    fn an_absence_needs_30_minutes_and_can_grow() {
        let mut t = Times::default();
        assert!(!t.seen(10_000), "the first start is not an absence");
        assert!(!t.seen(10_000 + AWAY_SECS - 1));
        let left = t.seen;
        assert!(t.seen(left + AWAY_SECS));
        assert_eq!(t.period, Some((left, left + AWAY_SECS)));
        assert!(!t.seen(left + AWAY_SECS + 5));
        assert!(t.seen(left + 9 * AWAY_SECS));
        assert_eq!(t.period, Some((left, left + 9 * AWAY_SECS)));
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Times>(&text).unwrap(), t);
    }

    #[test]
    fn the_window_and_the_browser_share_the_absence() {
        let dir = std::env::temp_dir().join(format!("kartaro-away-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "Login".into(), ..Default::default() }).unwrap();
        let start = kartaro_core::now() - 2 * AWAY_SECS;
        let (mut window, mut browser) = (Away::open(&dir, true), Away::open(&dir, true));
        assert!(!window.used(&svc, start));
        // The human works in the browser, so the window has no absence.
        assert!(!browser.used(&svc, start + AWAY_SECS - 1));
        assert!(!window.used(&svc, start + AWAY_SECS + 60));

        // An absence with no work shows nothing.
        let left = start + AWAY_SECS + 60;
        assert!(browser.used(&svc, left + AWAY_SECS));
        assert!(browser.digest().is_none() && browser.times.period.is_none());

        // The work of an agent in the next absence shows in both, until one of them dismisses it.
        let review = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        svc.update_task(&Actor::Agent("pi".into()), "api#1", review).unwrap();
        browser.times.seen = start;
        browser.save();
        let mut window = Away::open(&dir, true);
        assert!(window.used(&svc, kartaro_core::now() + 1));
        browser.reload(&svc);
        for away in [&window, &browser] {
            let (digest, from, _) = away.digest().unwrap();
            assert_eq!((digest.review.len(), from), (1, start));
            assert_eq!(line(digest), "While you were away: 1 to review");
        }
        browser.dismiss();
        window.reload(&svc);
        assert!(window.digest().is_none() && browser.digest().is_none());
        // Windows does not delete a file that is open.
        drop(svc);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_group_tells_how_many_items_do_not_show() {
        let item = DigestItem { reference: None, title: "A".into(), detail: "exit 1\nmore".into() };
        assert_eq!(detail(&item), "exit 1");
        assert_eq!(more(&vec![item.clone(); ITEMS_SHOWN]), None);
        assert_eq!(more(&vec![item; ITEMS_SHOWN + 2]).as_deref(), Some("and 2 more"));
    }
}
