//! Permission for one foreground action. The WebView never gets a persistent
//! profile grant. A preference is not an arm; opening Settings is not capture.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Preference {
    #[default]
    Ask,
    Pending, // explicitly opted in, first successful OS/WebView permission still required
    Remembered,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Decision {
    Deny,
    Prompt,
    AllowOnce,
}

pub(super) fn mic_action(action: &str) -> bool {
    matches!(
        action,
        "record-button" | "record-shortcut" | "device-list" | "device-test"
    )
}

pub(super) fn trusted_origin(origin: &str) -> bool {
    matches!(
        origin,
        "http://tauri.localhost"
            | "https://tauri.localhost"
            | "http://tauri.localhost/"
            | "https://tauri.localhost/"
            | "http://tauri.localhost/chat.html"
            | "https://tauri.localhost/chat.html"
    )
}

#[derive(Default)]
pub(super) struct Gate {
    serial: u32,
    focus_epoch: u64,
    arm: Option<(u32, Preference, Instant)>,
    pending: Option<(u32, Instant)>,
}

impl Gate {
    pub(super) fn clear(&mut self) {
        self.arm = None;
        self.pending = None;
    }
    // A native consent bubble may temporarily take focus AFTER request(). Do not
    // discard its pending receipt; a not-yet-consumed arm must not survive blur.
    pub(super) fn lost_focus(&mut self) {
        self.arm = None;
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
    }
    pub(super) fn focus_epoch(&self) -> u64 {
        self.focus_epoch
    }
    pub(super) fn arm(&mut self, choice: Preference, now: Instant) -> u32 {
        self.clear();
        self.serial = self.serial.wrapping_add(1).max(1);
        self.arm = Some((self.serial, choice, now + Duration::from_secs(8)));
        self.serial
    }
    pub(super) fn request(&mut self, now: Instant, microphone: bool, trusted: bool) -> Decision {
        if !microphone || !trusted {
            return Decision::Deny;
        }
        let Some((id, choice, expires)) = self.arm.take() else {
            return Decision::Deny;
        };
        if now >= expires {
            return Decision::Deny;
        }
        match choice {
            Preference::Remembered => Decision::AllowOnce,
            Preference::Pending => {
                self.pending = Some((id, now + Duration::from_secs(180)));
                Decision::Prompt
            }
            _ => Decision::Prompt,
        }
    }
    pub(super) fn acquired(&mut self, ticket: u32, now: Instant) -> bool {
        if self
            .pending
            .is_some_and(|(id, until)| id == ticket && now < until)
        {
            self.pending = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_origins_only() {
        assert!(trusted_origin("https://tauri.localhost/chat.html"));
        for url in [
            "https://example.test",
            "https://tauri.localhost:9443/",
            "https://tauri.localhost.example.test",
            "http://tauri.localhost/other.html",
        ] {
            assert!(!trusted_origin(url));
        }
    }
    #[test]
    fn no_arm_or_opt_in_alone_never_allows_capture() {
        let n = Instant::now();
        let mut g = Gate::default();
        assert_eq!(g.request(n, true, true), Decision::Deny);
        g.arm(Preference::Remembered, n);
        g.clear();
        assert_eq!(g.request(n, true, true), Decision::Deny);
        g.arm(Preference::Remembered, n);
        assert_eq!(
            g.request(n + Duration::from_secs(8), true, true),
            Decision::Deny
        );
        g.arm(Preference::Ask, n);
        assert_eq!(g.request(n, true, true), Decision::Prompt);
    }
    #[test]
    fn remember_exactly_one_successful_foreground_request() {
        let n = Instant::now();
        let mut g = Gate::default();
        let a = g.arm(Preference::Pending, n);
        assert!(!g.acquired(a, n));
        assert_eq!(g.request(n, true, true), Decision::Prompt);
        assert!(!g.acquired(a + 1, n));
        assert!(g.acquired(a, n));
        assert!(!g.acquired(a, n));
        g.arm(Preference::Remembered, n);
        assert_eq!(g.request(n, false, true), Decision::Deny);
        assert_eq!(g.request(n, true, false), Decision::Deny);
        assert_eq!(g.request(n, true, true), Decision::AllowOnce);
        assert_eq!(g.request(n, true, true), Decision::Deny);
        g.arm(Preference::Remembered, n);
        let epoch = g.focus_epoch();
        g.lost_focus();
        assert_ne!(g.focus_epoch(), epoch);
        assert_eq!(g.request(n, true, true), Decision::Deny);
    }
    #[test]
    fn async_capture_uses_explicit_control_not_com_gesture_at_callback_time() {
        let n = Instant::now();
        let mut g = Gate::default();
        for origin in [
            "record-button",
            "record-shortcut",
            "device-list",
            "device-test",
        ] {
            assert!(mic_action(origin));
            g.arm(Preference::Remembered, n);
            // After async IPC there need not be a COM user-activation flag left.
            assert_eq!(
                g.request(n + Duration::from_secs(3), true, true),
                Decision::AllowOnce
            );
            assert_eq!(g.request(n, true, true), Decision::Deny);
        }
        assert!(!mic_action(""));
        assert!(!mic_action("page-load"));
    }
    #[test]
    fn slow_denied_or_replaced_requests_do_not_establish_grant() {
        let n = Instant::now();
        let mut g = Gate::default();
        let a = g.arm(Preference::Pending, n);
        assert_eq!(g.request(n, true, true), Decision::Prompt);
        assert!(!g.acquired(a, n + Duration::from_secs(181)));
        let b = g.arm(Preference::Pending, n);
        assert!(!g.acquired(a, n));
        assert!(!g.acquired(b, n));
        g.request(n, true, true);
        g.clear();
        assert!(!g.acquired(b, n));
    }
}
