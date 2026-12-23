//! Tracks whether anyone still has the map page open.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long to stay running after the last page closes. Covers reloads.
const CLOSED_GRACE: Duration = Duration::from_secs(10);
/// How long to wait for the browser to start and show the page at all.
const OPENING_GRACE: Duration = Duration::from_secs(60);

pub struct Presence(Mutex<State>);

struct State {
    open_pages: usize,
    ever_opened: bool,
    /// When a page last opened or closed, or the launcher last called.
    changed: Instant,
}

impl Default for Presence {
    fn default() -> Self {
        Self(Mutex::new(State { open_pages: 0, ever_opened: false, changed: Instant::now() }))
    }
}

impl Presence {
    pub fn page_opened(&self) {
        let mut s = self.0.lock().unwrap();
        s.open_pages += 1;
        s.ever_opened = true;
        s.changed = Instant::now();
    }

    pub fn page_closed(&self) {
        let mut s = self.0.lock().unwrap();
        s.open_pages -= 1;
        s.changed = Instant::now();
    }

    /// A page is about to open, so start the countdown again.
    pub fn expect_page(&self) {
        let mut s = self.0.lock().unwrap();
        s.ever_opened = false;
        s.changed = Instant::now();
    }

    pub fn abandoned(&self) -> bool {
        self.abandoned_at(Instant::now())
    }

    fn abandoned_at(&self, now: Instant) -> bool {
        let s = self.0.lock().unwrap();
        let grace = if s.ever_opened { CLOSED_GRACE } else { OPENING_GRACE };
        s.open_pages == 0 && now.saturating_duration_since(s.changed) >= grace
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abandoned_only_after_the_last_page_closes() {
        let p = Presence::default();
        let after = |s| Instant::now() + Duration::from_secs(s);
        assert!(!p.abandoned_at(after(55)) && p.abandoned_at(after(61)));
        p.page_opened();
        p.page_opened();
        p.page_closed();
        assert!(!p.abandoned_at(after(3600)));
        p.page_closed();
        assert!(!p.abandoned_at(after(9)) && p.abandoned_at(after(11)));
        p.expect_page();
        assert!(!p.abandoned_at(after(11)));
    }
}
