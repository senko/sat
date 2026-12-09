//! Activity tests: real byte sequences go through a `Screen`, its events
//! through an `Activity` (no PTY, a fake clock).

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

use std::time::{Duration, Instant};

use sat_term::{
    Screen,
    activity::{Activity, MAX_RECORDS, State},
};

struct Rig {
    screen: Screen,
    activity: Activity,
    now: Instant,
}

impl Rig {
    fn new(visible: bool) -> Self {
        Self {
            screen: Screen::new(80, 24).expect("screen"),
            activity: Activity::new(visible),
            now: Instant::now(),
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.screen.feed(bytes);
        self.activity.on_output(bytes.len(), self.now);
        for event in self.screen.take_events() {
            self.activity.on_event(&event, self.now);
        }
    }

    fn advance(&mut self, d: Duration) {
        self.now += d;
    }

    fn state(&self) -> Option<State> {
        self.activity.state(self.now)
    }

    /// Lets the output window pass, so that output alone gives nothing.
    fn settle(&mut self) {
        self.advance(Duration::from_secs(20));
    }
}

fn b64(text: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                let index = usize::try_from((n >> (18 - 6 * i)) & 63).expect("6 bits");
                out.push(char::from(T.get(index).copied().expect("index below 64")));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn report(fields: &str) -> Vec<u8> {
    format!("\x1b]7501;{fields}\x1b\\").into_bytes()
}

#[test]
fn support_query_is_answered_before_da1() {
    let mut screen = Screen::new(80, 24).expect("screen");
    screen.feed(b"\x1b]7501;?\x1b\\\x1b[c");
    let reply = String::from_utf8(screen.take_replies()).expect("UTF-8 reply");
    let osc = reply.find("\x1b]7501").expect("the 7501 reply");
    let da1 = reply.find("\x1b[?").expect("the DA1 reply");
    assert!(osc < da1, "reply order: {reply:?}");
}

#[test]
fn working_then_done_with_message() {
    let mut rig = Rig::new(false);
    let msg = b64("Building the project");
    rig.feed(&report(&format!("state=working:progress=40:msg={msg}")));
    rig.settle();
    assert_eq!(rig.state(), Some(State::Working));
    rig.feed(&report("state=done"));
    rig.settle();
    assert_eq!(rig.state(), Some(State::Done));
    rig.activity.set_visible(true);
    assert_eq!(rig.state(), None);
}

#[test]
fn blocked_error_and_clear() {
    let mut rig = Rig::new(false);
    rig.feed(&report("state=blocked:kind=permission:app=claude-code"));
    rig.settle();
    assert_eq!(rig.state(), Some(State::NeedsYou));
    rig.feed(&report("state=error:id=job"));
    rig.settle();
    // The blocked root record still wins.
    assert_eq!(rig.state(), Some(State::NeedsYou));
    rig.feed(&report("state=working"));
    rig.settle();
    assert_eq!(rig.state(), Some(State::Error));
    rig.feed(&report("state=clear:id=job"));
    rig.settle();
    assert_eq!(rig.state(), Some(State::Working));
    rig.feed(&report("state=clear"));
    rig.settle();
    assert_eq!(rig.state(), None);
}

#[test]
fn invalid_reports_change_nothing() {
    let mut rig = Rig::new(false);
    for bad in [
        "state=bogus",
        "state=working:progress=abc",
        "kind=permission",
        "",
        "state=blocked:msg=!!!notbase64",
        "state=working:state=done:state=error",
    ] {
        rig.feed(&report(bad));
    }
    rig.settle();
    // Whatever the engine accepted, the screen and tracker still work.
    rig.feed(&report("state=clear"));
    rig.settle();
    assert_eq!(rig.state(), None);
}

#[test]
fn progress_bell_and_notifications() {
    let mut rig = Rig::new(false);
    rig.feed(b"\x1b]9;4;3\x07");
    assert_eq!(rig.state(), Some(State::Working));
    rig.feed(b"\x1b]9;4;2;50\x07");
    rig.settle();
    assert_eq!(rig.state(), Some(State::Error));
    rig.feed(b"\x1b]9;4;1;10\x07");
    assert_eq!(rig.state(), Some(State::Working));
    rig.feed(b"\x1b]9;4;0\x07");
    rig.settle();
    assert_eq!(rig.state(), None);
    rig.feed(b"\x07");
    rig.settle();
    assert_eq!(rig.state(), Some(State::NeedsYou));
    rig.activity.set_visible(true);
    assert_eq!(rig.state(), None);
    rig.activity.set_visible(false);
    rig.feed(b"\x1b]777;notify;Title;Body\x07");
    rig.settle();
    assert_eq!(rig.state(), Some(State::NeedsYou));
    rig.activity.set_visible(true);
    rig.activity.set_visible(false);
    rig.feed(b"\x1b]9;hello\x07");
    rig.settle();
    assert_eq!(rig.state(), Some(State::NeedsYou));
}

#[test]
fn progress_expires_after_15_seconds() {
    let mut rig = Rig::new(false);
    rig.feed(b"\x1b]9;4;1;10\x07");
    rig.advance(Duration::from_secs(14));
    assert_eq!(rig.state(), Some(State::Working));
    rig.advance(Duration::from_secs(2));
    assert_eq!(rig.state(), None);
}

#[test]
fn prompt_start_ends_live_records() {
    let mut rig = Rig::new(false);
    rig.feed(&report("state=working"));
    rig.feed(&report("state=blocked:id=x"));
    rig.settle();
    assert_eq!(rig.state(), Some(State::NeedsYou));
    rig.feed(b"\x1b]133;B\x07");
    assert_eq!(rig.activity.record_count(), 2);
    rig.feed(b"\x1b]133;A\x07");
    rig.settle();
    assert_eq!(rig.state(), None);
    assert_eq!(rig.activity.record_count(), 0);
}

#[test]
fn a_non_zero_exit_code_is_an_error() {
    for (bytes, expected) in [
        (&b"\x1b]133;D;1\x07"[..], Some(State::Error)),
        (b"\x1b]133;D;130\x1b\\", Some(State::Error)),
        (b"\x1b]133;D;2;aid=7\x07", Some(State::Error)),
        (b"\x1b]133;D;0\x07", None),
        (b"\x1b]133;D\x07", None),
        (b"\x1b]133;D;x\x07", None),
    ] {
        let mut rig = Rig::new(false);
        rig.feed(bytes);
        rig.settle();
        assert_eq!(
            rig.state(),
            expected,
            "{:?}",
            String::from_utf8_lossy(bytes)
        );
        rig.activity.set_visible(true);
        assert_eq!(rig.state(), None);
    }
}

#[test]
fn full_reset_clears_records_and_progress() {
    let mut rig = Rig::new(false);
    rig.feed(&report("state=error"));
    rig.feed(b"\x1b]9;4;1;5\x07");
    rig.feed(b"\x1bc");
    rig.settle();
    assert_eq!(rig.state(), None);
    assert_eq!(rig.activity.record_count(), 0);
}

#[test]
fn a_thousand_ids_keep_at_most_256_records() {
    let mut rig = Rig::new(false);
    for i in 0..1000 {
        rig.feed(&report(&format!("state=done:id=job{i}")));
        assert!(rig.activity.record_count() <= MAX_RECORDS);
    }
    assert_eq!(rig.activity.record_count(), MAX_RECORDS);
    // Nested ids and clear storms.
    for i in 0..1000 {
        rig.feed(&report(&format!("state=working:id=a/b{i}/c")));
        rig.feed(&report(&format!("state=clear:id=a/b{}", i / 2)));
    }
    assert!(rig.activity.record_count() <= MAX_RECORDS);
    rig.feed(&report("state=clear"));
    assert_eq!(rig.activity.record_count(), 0);
}

#[test]
fn hostile_files_through_the_tracker() {
    let dir = common::fixtures().join("hostile/pty");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("hostile directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read");
        for chunk in [bytes.len().max(1), 4093, 7] {
            let mut rig = Rig::new(false);
            for (i, piece) in bytes.chunks(chunk).enumerate() {
                rig.feed(piece);
                rig.advance(Duration::from_millis(100));
                let _ = rig.state();
                let _ = rig.activity.next_deadline(rig.now);
                rig.activity.observe_program(i % 3 == 0, rig.now);
            }
            assert!(rig.activity.record_count() <= MAX_RECORDS);
            let _ = rig.screen.take_replies();
        }
        count += 1;
    }
    assert!(count >= 15, "only {count} hostile files found");
}
