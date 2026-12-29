//! The activity state of one shell: needs you, error, done or working
//! (ADR 0017, `docs/m3-survey.md`).
//!
//! [`Activity`] is a pure state machine. The caller feeds it the events of
//! the [`Screen`](crate::Screen), "output arrived", observations of the
//! foreground program and visibility, each with an explicit time. It never
//! reads a clock, so tests use a fake one. [`Activity::state`] gives the
//! state at a time, and [`Activity::next_deadline`] the next time at which
//! the state, or a pending check, can change without new input, so that the
//! caller sets one timer.
//!
//! Program status records follow
//! <https://www.superlogical.com/rex/docs/build/program-status> as the
//! libghostty-vt header describes it.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::screen::{Event, Progress, PromptMark, StatusState};

/// Output of a hidden shell within this time before `now` means working.
pub const OUTPUT_WINDOW: Duration = Duration::from_secs(5);

/// A progress report (OSC 9;4) that no update refreshed for this long ends
/// (Ghostty and iTerm2 do the same).
pub const PROGRESS_TIMEOUT: Duration = Duration::from_secs(15);

/// A foreground program counts as ended when the shell stays in front for
/// this long, so that a loop of short commands gives no mark.
pub const DONE_DEBOUNCE: Duration = Duration::from_secs(1);

/// The most program status records that one shell keeps. The spec allows
/// at least 64. At the limit, the record that was updated longest ago goes.
pub const MAX_RECORDS: usize = 256;

/// The activity state of a shell. Variants are in priority order: the
/// first that applies is the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// A bell or notification arrived while hidden, or a program reports
    /// that it is blocked.
    NeedsYou,
    /// A program reports an error, progress failed (OSC 9;4 state 2), or
    /// the shell reported a non-zero exit code (OSC 133;D) while hidden.
    Error,
    /// A program reports done, or a foreground program ended while hidden.
    Done,
    /// A program reports working or progress, or the hidden shell had
    /// recent output.
    Working,
}

/// One program status record.
#[derive(Debug, Clone, Copy)]
struct Record {
    state: StatusState,
    /// Order of the last update; the lowest goes first at the limit.
    updated: u64,
    /// For done and error: the user has seen it.
    seen: bool,
}

/// The marks that events of a hidden shell set. Showing the shell clears
/// them.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent marks that are set separately and cleared together"
)]
struct Marks {
    /// A bell or notification arrived.
    needs: bool,
    /// OSC 9;4 state 2 arrived.
    progress_error: bool,
    /// The shell reported a command end with a non-zero exit code
    /// (OSC 133;D). A program that starts later does not clear it: prompt
    /// hooks can start programs after the report.
    command_failed: bool,
    /// A foreground program ended and stayed away for [`DONE_DEBOUNCE`].
    command_done: bool,
}

/// The activity tracker of one shell. See the module documentation.
#[derive(Debug, Clone)]
pub struct Activity {
    visible: bool,
    marks: Marks,
    /// Program status records by id.
    records: BTreeMap<String, Record>,
    /// Counter for [`Record::updated`].
    clock: u64,
    /// Time of the last active progress report (OSC 9;4 states 1, 3, 4).
    progress_at: Option<Instant>,
    /// Time of the last output while hidden. Output while visible does
    /// not count: the echo of the command that the user typed comes just
    /// before the switch.
    last_output: Option<Instant>,
    /// The last foreground observation.
    program_running: bool,
    /// Since when the program is not running, after it ended while hidden
    /// and before the debounce passed.
    ended_at: Option<Instant>,
}

impl Default for Activity {
    /// A tracker of a visible shell without any activity.
    fn default() -> Self {
        Self::new(true)
    }
}

impl Activity {
    /// Creates a tracker. `visible` tells whether the shell is shown now.
    #[must_use]
    pub fn new(visible: bool) -> Self {
        Self {
            visible,
            marks: Marks::default(),
            records: BTreeMap::new(),
            clock: 0,
            progress_at: None,
            last_output: None,
            program_running: false,
            ended_at: None,
        }
    }

    /// True when the shell is shown.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The number of program status records (for tests and diagnostics).
    #[must_use]
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// Tells the tracker that the shell is shown or hidden. Showing it
    /// clears the marks (bell, notification, progress error, failed and
    /// done command) and the output time, and marks done and error records
    /// as seen. Live states stay.
    ///
    /// Before hiding a shell, call [`Activity::observe_program`] with the
    /// current foreground state: a program that ended while the shell was
    /// visible must not count as ended while hidden.
    pub fn set_visible(&mut self, visible: bool) {
        if visible && !self.visible {
            self.marks = Marks::default();
            self.ended_at = None;
            self.last_output = None;
            for record in self.records.values_mut() {
                record.seen = true;
            }
        }
        self.visible = visible;
    }

    /// Feeds one event of the screen.
    pub fn on_event(&mut self, event: &Event, now: Instant) {
        match event {
            Event::Bell | Event::Notification { .. } => {
                if !self.visible {
                    self.marks.needs = true;
                }
            }
            Event::ProgressReport { state, .. } => self.on_progress(*state, now),
            Event::ProgramStatus { state, id, .. } => self.on_status(*state, id),
            Event::Prompt(PromptMark::PromptStart) => self.remove_live_records(),
            Event::Prompt(PromptMark::CommandEnd {
                exit_code: Some(code),
            }) => {
                if *code != 0 && !self.visible {
                    self.marks.command_failed = true;
                }
            }
            Event::Reset => {
                self.records.clear();
                self.progress_at = None;
            }
            Event::Prompt(_)
            | Event::TitleChanged(_)
            | Event::WorkingDirectory(_)
            | Event::ClipboardWrite { .. } => {}
        }
    }

    /// Output arrived: `bytes` read from the PTY. Counts only while the
    /// shell is hidden. O(1), no allocation.
    pub fn on_output(&mut self, bytes: usize, now: Instant) {
        if bytes > 0 && !self.visible {
            self.last_output = Some(now);
        }
    }

    /// Feeds an observation of the foreground program (`true` when
    /// `Session::program_running` is true). Call it after output (also
    /// while the shell is visible), before hiding the shell, and at the
    /// time that [`Activity::next_deadline`] gives. A program that starts
    /// again clears the command done mark: done means "back at the
    /// prompt".
    pub fn observe_program(&mut self, program_running: bool, now: Instant) {
        if program_running {
            self.marks.command_done = false;
            self.ended_at = None;
        } else if self.program_running {
            // The program ended.
            self.remove_live_records();
            if !self.visible {
                self.ended_at = Some(now);
            }
        } else if let Some(since) = self.ended_at
            && now.saturating_duration_since(since) >= DONE_DEBOUNCE
        {
            self.ended_at = None;
            self.marks.command_done = true;
        }
        self.program_running = program_running;
    }

    /// The state at `now`, or `None` when the shell shows nothing.
    #[must_use]
    pub fn state(&self, now: Instant) -> Option<State> {
        let any = |state: StatusState, unseen_only: bool| {
            self.records
                .values()
                .any(|r| r.state == state && !(unseen_only && r.seen))
        };
        if self.marks.needs || any(StatusState::Blocked, false) {
            Some(State::NeedsYou)
        } else if self.marks.progress_error
            || self.marks.command_failed
            || any(StatusState::Error, true)
        {
            Some(State::Error)
        } else if self.marks.command_done || any(StatusState::Done, true) {
            Some(State::Done)
        } else if any(StatusState::Working, false)
            || within(self.progress_at, PROGRESS_TIMEOUT, now)
            || within(self.last_output, OUTPUT_WINDOW, now)
        {
            Some(State::Working)
        } else {
            None
        }
    }

    /// The next time at which [`Activity::state`] can change without new
    /// input, or at which the caller must observe the foreground program
    /// again (a pending "done" check; a time that has passed gives `now`).
    /// `None` when nothing is pending.
    #[must_use]
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let expiries = [
            self.progress_at.map(|t| (t, PROGRESS_TIMEOUT)),
            self.last_output.map(|t| (t, OUTPUT_WINDOW)),
        ]
        .into_iter()
        .flatten()
        .filter(|(t, d)| within(Some(*t), *d, now))
        .filter_map(|(t, d)| t.checked_add(d));
        let check = self
            .ended_at
            .and_then(|t| t.checked_add(DONE_DEBOUNCE))
            .map(|t| t.max(now));
        expiries.chain(check).min()
    }

    fn on_progress(&mut self, state: Progress, now: Instant) {
        match state {
            Progress::Remove => self.progress_at = None,
            Progress::Set | Progress::Indeterminate | Progress::Pause => {
                self.progress_at = Some(now);
                self.marks.progress_error = false;
            }
            Progress::Error => {
                self.progress_at = None;
                if !self.visible {
                    self.marks.progress_error = true;
                }
            }
        }
    }

    fn on_status(&mut self, state: StatusState, id: &str) {
        match state {
            StatusState::Clear if id.is_empty() => self.records.clear(),
            StatusState::Clear => {
                self.records.remove(id);
                let prefix = format!("{id}/");
                self.records.retain(|k, _| !k.starts_with(&prefix));
            }
            // An idle report replaces its record with nothing to show.
            StatusState::Idle => {
                self.records.remove(id);
            }
            StatusState::Working
            | StatusState::Done
            | StatusState::Blocked
            | StatusState::Error => {
                if !self.records.contains_key(id) && self.records.len() >= MAX_RECORDS {
                    self.evict_oldest();
                }
                self.clock = self.clock.wrapping_add(1);
                let record = Record {
                    state,
                    updated: self.clock,
                    seen: self.visible,
                };
                self.records.insert(id.to_owned(), record);
            }
        }
    }

    /// Removes the record updated longest ago, preferring records that do
    /// not hold a live state (working, blocked), so that a flood of done
    /// reports does not push out a blocked one.
    fn evict_oldest(&mut self) {
        let oldest = self
            .records
            .iter()
            .min_by_key(|(_, r)| (is_live(r.state), r.updated))
            .map(|(k, _)| k.clone());
        if let Some(key) = oldest {
            self.records.remove(&key);
        }
    }

    /// Removes working and blocked records (the program ended, or a new
    /// shell prompt started). [`Activity::observe_program`] does it at the
    /// end of a program; call it for an end that it cannot see.
    pub fn remove_live_records(&mut self) {
        self.records.retain(|_, r| !is_live(r.state));
    }
}

/// True for the states that a record holds only while the program runs.
fn is_live(state: StatusState) -> bool {
    matches!(state, StatusState::Working | StatusState::Blocked)
}

/// True when `at` is set and less than `window` before `now`.
fn within(at: Option<Instant>, window: Duration, now: Instant) -> bool {
    at.is_some_and(|t| now.saturating_duration_since(t) < window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::StatusKind;

    const S: Duration = Duration::from_secs(1);

    struct Clock(Instant);

    impl Clock {
        fn new() -> Self {
            Self(Instant::now())
        }
        fn advance(&mut self, d: Duration) -> Instant {
            self.0 += d;
            self.0
        }
        fn now(&self) -> Instant {
            self.0
        }
    }

    fn status(state: StatusState, id: &str) -> Event {
        Event::ProgramStatus {
            state,
            kind: StatusKind::None,
            progress: None,
            id: id.into(),
            app: String::new(),
            title: String::new(),
            message: String::new(),
        }
    }

    fn progress(state: Progress) -> Event {
        Event::ProgressReport {
            state,
            percent: None,
        }
    }

    fn notification() -> Event {
        Event::Notification {
            title: String::new(),
            body: "x".into(),
        }
    }

    fn hidden() -> (Activity, Clock) {
        (Activity::new(false), Clock::new())
    }

    #[test]
    fn nothing_shows_nothing() {
        let (a, c) = hidden();
        assert_eq!(a.state(c.now()), None);
        assert_eq!(a.next_deadline(c.now()), None);
    }

    #[test]
    fn bell_and_notification_mark_only_while_hidden() {
        for event in [Event::Bell, notification()] {
            let (mut a, c) = hidden();
            a.on_event(&event, c.now());
            assert_eq!(a.state(c.now()), Some(State::NeedsYou));
            let mut v = Activity::new(true);
            v.on_event(&event, c.now());
            assert_eq!(v.state(c.now()), None);
            // Leaving after the event leaves no mark.
            v.set_visible(false);
            assert_eq!(v.state(c.now()), None);
        }
    }

    #[test]
    fn becoming_visible_clears_the_marks() {
        let (mut a, c) = hidden();
        a.on_event(&Event::Bell, c.now());
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn priority_order() {
        let (mut a, c) = hidden();
        a.on_output(10, c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
        a.on_event(&status(StatusState::Done, "d"), c.now());
        assert_eq!(a.state(c.now()), Some(State::Done));
        a.on_event(&status(StatusState::Error, "e"), c.now());
        assert_eq!(a.state(c.now()), Some(State::Error));
        a.on_event(&status(StatusState::Blocked, "b"), c.now());
        assert_eq!(a.state(c.now()), Some(State::NeedsYou));
        a.on_event(&status(StatusState::Clear, ""), c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
    }

    #[test]
    fn output_is_working_for_five_seconds() {
        let (mut a, mut c) = hidden();
        a.on_output(0, c.now());
        assert_eq!(a.state(c.now()), None);
        a.on_output(1, c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
        assert_eq!(a.next_deadline(c.now()), Some(c.now() + OUTPUT_WINDOW));
        let again = c.advance(Duration::from_millis(4999));
        a.on_output(5, again);
        assert_eq!(
            a.state(c.advance(Duration::from_millis(4999))),
            Some(State::Working)
        );
        let end = again + OUTPUT_WINDOW;
        assert_eq!(a.next_deadline(c.now()), Some(end));
        assert_eq!(a.state(end), None);
        assert_eq!(a.next_deadline(end), None);
    }

    #[test]
    fn live_states_show_at_once_when_hidden() {
        let c = Clock::new();
        let mut a = Activity::new(true);
        a.on_event(&status(StatusState::Working, ""), c.now());
        a.on_event(&progress(Progress::Set), c.now());
        a.set_visible(false);
        assert_eq!(a.state(c.now()), Some(State::Working));
        let mut b = Activity::new(true);
        b.on_event(&status(StatusState::Blocked, ""), c.now());
        b.set_visible(false);
        assert_eq!(b.state(c.now()), Some(State::NeedsYou));
    }

    #[test]
    fn blocked_and_working_records_are_live() {
        let (mut a, c) = hidden();
        a.on_event(&status(StatusState::Blocked, ""), c.now());
        assert_eq!(a.state(c.now()), Some(State::NeedsYou));
        // The same record becomes working: it replaces the old state.
        a.on_event(&status(StatusState::Working, ""), c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
        a.on_event(&status(StatusState::Idle, ""), c.now());
        assert_eq!(a.state(c.now()), None);
        assert_eq!(a.record_count(), 0);
    }

    #[test]
    fn live_records_end_with_the_program_and_the_prompt() {
        let (mut a, mut c) = hidden();
        a.observe_program(true, c.now());
        a.on_event(&status(StatusState::Working, "a"), c.now());
        a.on_event(&status(StatusState::Blocked, "b"), c.now());
        a.on_event(&status(StatusState::Done, "c"), c.now());
        a.observe_program(false, c.advance(S));
        assert_eq!(a.record_count(), 1);
        assert_eq!(a.state(c.now()), Some(State::Done));

        let (mut p, c) = hidden();
        p.on_event(&status(StatusState::Working, "a"), c.now());
        p.on_event(&Event::Prompt(PromptMark::InputStart), c.now());
        assert_eq!(p.record_count(), 1);
        p.on_event(&Event::Prompt(PromptMark::PromptStart), c.now());
        assert_eq!(p.record_count(), 0);
    }

    #[test]
    fn done_and_error_records_stay_until_seen() {
        let (mut a, mut c) = hidden();
        a.on_event(&status(StatusState::Done, "a"), c.now());
        a.on_event(&status(StatusState::Error, "b"), c.now());
        assert_eq!(a.state(c.advance(S * 100)), Some(State::Error));
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn report_while_visible_is_seen_at_once() {
        let c = Clock::new();
        let mut a = Activity::new(true);
        a.on_event(&status(StatusState::Done, ""), c.now());
        a.on_event(&status(StatusState::Error, "x"), c.now());
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
        // A new report while hidden is not seen; it replaces the record.
        a.on_event(&status(StatusState::Done, ""), c.now());
        assert_eq!(a.state(c.now()), Some(State::Done));
    }

    #[test]
    fn a_report_replaces_its_record() {
        let (mut a, c) = hidden();
        a.on_event(&status(StatusState::Error, "a"), c.now());
        a.on_event(&status(StatusState::Done, "a"), c.now());
        assert_eq!(a.record_count(), 1);
        assert_eq!(a.state(c.now()), Some(State::Done));
    }

    #[test]
    fn clear_removes_the_subtree() {
        let (mut a, c) = hidden();
        for id in ["a", "a/b", "a/b/c", "ab", "x"] {
            a.on_event(&status(StatusState::Error, id), c.now());
        }
        a.on_event(&status(StatusState::Clear, "a"), c.now());
        // "ab" and "x" stay.
        assert_eq!(a.record_count(), 2);
        a.on_event(&status(StatusState::Clear, "a/b"), c.now());
        assert_eq!(a.record_count(), 2);
        a.on_event(&status(StatusState::Clear, ""), c.now());
        assert_eq!(a.record_count(), 0);
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn records_are_limited_and_the_oldest_update_goes() {
        let (mut a, c) = hidden();
        a.on_event(&status(StatusState::Blocked, "first"), c.now());
        for i in 0..MAX_RECORDS - 1 {
            a.on_event(&status(StatusState::Done, &format!("id{i}")), c.now());
        }
        assert_eq!(a.record_count(), MAX_RECORDS);
        // Update "first": it is now the newest; "id0" is the oldest.
        a.on_event(&status(StatusState::Blocked, "first"), c.now());
        a.on_event(&status(StatusState::Done, "new"), c.now());
        assert_eq!(a.record_count(), MAX_RECORDS);
        assert!(a.records.contains_key("first"));
        assert!(a.records.contains_key("new"));
        assert!(!a.records.contains_key("id0"));
        assert!(a.records.contains_key("id1"));
        for i in 0..1000 {
            a.on_event(&status(StatusState::Done, &format!("many{i}")), c.now());
        }
        assert_eq!(a.record_count(), MAX_RECORDS);
    }

    #[test]
    fn eviction_keeps_live_records() {
        let (mut a, c) = hidden();
        a.on_event(&status(StatusState::Blocked, "root"), c.now());
        a.on_event(&status(StatusState::Working, "job"), c.now());
        for i in 0..1000 {
            a.on_event(&status(StatusState::Done, &format!("d{i}")), c.now());
        }
        assert_eq!(a.record_count(), MAX_RECORDS);
        assert!(a.records.contains_key("root"));
        assert!(a.records.contains_key("job"));
        assert_eq!(a.state(c.now()), Some(State::NeedsYou));
        // With only live records, the oldest live one goes.
        let (mut b, c) = hidden();
        for i in 0..=MAX_RECORDS {
            b.on_event(&status(StatusState::Working, &format!("w{i}")), c.now());
        }
        assert_eq!(b.record_count(), MAX_RECORDS);
        assert!(!b.records.contains_key("w0"));
        assert!(b.records.contains_key(&format!("w{MAX_RECORDS}")));
    }

    #[test]
    fn progress_is_working_until_removed_or_expired() {
        let (mut a, mut c) = hidden();
        a.on_event(&progress(Progress::Set), c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
        assert_eq!(a.next_deadline(c.now()), Some(c.now() + PROGRESS_TIMEOUT));
        assert_eq!(
            a.state(c.advance(Duration::from_millis(14_999))),
            Some(State::Working)
        );
        assert_eq!(a.state(c.advance(Duration::from_millis(1))), None);
        assert_eq!(a.next_deadline(c.now()), None);
        for p in [Progress::Indeterminate, Progress::Pause] {
            a.on_event(&progress(p), c.now());
            assert_eq!(a.state(c.now()), Some(State::Working));
            a.on_event(&progress(Progress::Remove), c.now());
            assert_eq!(a.state(c.now()), None);
        }
        // A refresh restarts the 15 s.
        a.on_event(&progress(Progress::Set), c.now());
        a.on_event(&progress(Progress::Set), c.advance(10 * S));
        assert_eq!(a.state(c.advance(10 * S)), Some(State::Working));
    }

    #[test]
    fn progress_error_marks_while_hidden_and_active_progress_replaces_it() {
        let (mut a, mut c) = hidden();
        a.on_event(&progress(Progress::Set), c.now());
        a.on_event(&progress(Progress::Error), c.now());
        assert_eq!(a.state(c.advance(100 * S)), Some(State::Error));
        a.on_event(&progress(Progress::Remove), c.now());
        assert_eq!(a.state(c.now()), Some(State::Error));
        a.on_event(&progress(Progress::Indeterminate), c.now());
        assert_eq!(a.state(c.now()), Some(State::Working));
        a.on_event(&progress(Progress::Error), c.now());
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
        // While visible: no mark.
        a.on_event(&progress(Progress::Error), c.now());
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn a_program_that_ends_while_hidden_is_done_after_one_second() {
        let (mut a, mut c) = hidden();
        a.observe_program(true, c.now());
        assert_eq!(a.state(c.now()), None);
        a.observe_program(false, c.advance(10 * S));
        assert_eq!(a.state(c.now()), None);
        let due = c.now() + DONE_DEBOUNCE;
        assert_eq!(a.next_deadline(c.now()), Some(due));
        // Observed too early: still pending.
        a.observe_program(false, c.advance(Duration::from_millis(500)));
        assert_eq!(a.state(c.now()), None);
        assert_eq!(a.next_deadline(c.now()), Some(due));
        a.observe_program(false, due);
        assert_eq!(a.state(due), Some(State::Done));
        assert_eq!(a.next_deadline(due), None);
        // The mark stays, and further observations keep it.
        a.observe_program(false, c.advance(100 * S));
        assert_eq!(a.state(c.now()), Some(State::Done));
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn a_due_check_gives_now_as_deadline() {
        let (mut a, mut c) = hidden();
        a.observe_program(true, c.now());
        a.observe_program(false, c.now());
        let late = c.advance(5 * S);
        assert_eq!(a.next_deadline(late), Some(late));
    }

    #[test]
    fn a_loop_of_short_commands_is_not_done() {
        let (mut a, mut c) = hidden();
        for _ in 0..20 {
            a.observe_program(true, c.advance(Duration::from_millis(300)));
            a.observe_program(false, c.advance(Duration::from_millis(300)));
            // The GUI re-observes at the deadline, before the debounce.
            a.observe_program(false, c.advance(Duration::from_millis(300)));
        }
        assert_eq!(a.state(c.now()), None);
        a.observe_program(true, c.advance(Duration::from_millis(100)));
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn a_program_that_starts_again_clears_the_done_mark() {
        let (mut a, mut c) = hidden();
        a.observe_program(true, c.now());
        a.observe_program(false, c.advance(S));
        a.observe_program(false, c.advance(S));
        assert_eq!(a.state(c.now()), Some(State::Done));
        a.observe_program(true, c.advance(S));
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn a_program_that_ends_while_visible_leaves_no_mark() {
        let mut c = Clock::new();
        let mut a = Activity::new(true);
        a.observe_program(true, c.now());
        a.observe_program(false, c.advance(S));
        a.set_visible(false);
        a.observe_program(false, c.advance(5 * S));
        assert_eq!(a.state(c.now()), None);
        // Becoming visible during the debounce cancels the check.
        let mut b = Activity::new(false);
        b.observe_program(true, c.now());
        b.observe_program(false, c.now());
        b.set_visible(true);
        assert_eq!(b.next_deadline(c.now()), None);
        b.observe_program(false, c.advance(5 * S));
        assert_eq!(b.state(c.now()), None);
    }

    #[test]
    fn reset_clears_records_and_progress_but_not_marks() {
        let (mut a, c) = hidden();
        a.on_event(&status(StatusState::Working, "a"), c.now());
        a.on_event(&progress(Progress::Set), c.now());
        a.on_event(&Event::Bell, c.now());
        a.on_event(&Event::Reset, c.now());
        assert_eq!(a.record_count(), 0);
        assert_eq!(a.state(c.now()), Some(State::NeedsYou));
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
    }

    #[test]
    fn deadline_is_the_earliest_pending_time() {
        let (mut a, mut c) = hidden();
        a.on_event(&progress(Progress::Set), c.now());
        a.on_output(1, c.advance(S));
        assert_eq!(a.next_deadline(c.now()), Some(c.now() + OUTPUT_WINDOW));
        a.observe_program(true, c.now());
        a.observe_program(false, c.now());
        assert_eq!(a.next_deadline(c.now()), Some(c.now() + DONE_DEBOUNCE));
    }

    #[test]
    fn output_counts_only_while_hidden() {
        let mut c = Clock::new();
        let mut a = Activity::new(true);
        // The echo of a command that the user typed just before the switch.
        a.on_output(10, c.now());
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
        assert_eq!(a.next_deadline(c.now()), None);
        a.on_output(10, c.advance(S));
        assert_eq!(a.state(c.now()), Some(State::Working));
        // Shown and hidden again within the window: the old output is gone.
        a.set_visible(true);
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
        assert_eq!(a.next_deadline(c.now()), None);
    }

    #[test]
    fn a_failed_command_while_hidden_is_an_error_until_seen() {
        let fail = Event::Prompt(PromptMark::CommandEnd { exit_code: Some(1) });
        let (mut a, mut c) = hidden();
        a.observe_program(true, c.now());
        a.observe_program(false, c.advance(S));
        a.on_event(&fail, c.now());
        assert_eq!(a.state(c.now()), Some(State::Error));
        // Error ranks above the command done mark that follows.
        a.observe_program(false, c.advance(S));
        assert!(a.marks.command_done);
        assert_eq!(a.state(c.now()), Some(State::Error));
        // A program that a prompt hook starts does not clear it.
        a.observe_program(true, c.now());
        assert_eq!(a.state(c.advance(100 * S)), Some(State::Error));
        a.set_visible(true);
        assert_eq!(a.state(c.now()), None);
        // While visible: no mark.
        a.on_event(&fail, c.now());
        a.set_visible(false);
        assert_eq!(a.state(c.now()), None);
        // Exit code 0, and an end without a code: no mark.
        for exit_code in [Some(0), None] {
            a.on_event(
                &Event::Prompt(PromptMark::CommandEnd { exit_code }),
                c.now(),
            );
            assert_eq!(a.state(c.now()), None);
        }
    }

    #[test]
    fn every_event_kind_is_accepted() {
        let (mut a, c) = hidden();
        for event in [
            Event::TitleChanged("t".into()),
            Event::WorkingDirectory("file:///".into()),
            Event::Prompt(PromptMark::CommandEnd { exit_code: Some(0) }),
            Event::Prompt(PromptMark::OutputStart),
        ] {
            a.on_event(&event, c.now());
        }
        assert_eq!(a.state(c.now()), None);
    }
}
