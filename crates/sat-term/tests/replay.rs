//! Replay of a recorded Claude Code session (`fixtures/pty/claude-code-trust.bin`):
//! the chunks go through a `Screen` with their recorded timing, the events
//! and the output to an `Activity` that is hidden from the start, with a
//! fake clock. No PTY and no GUI (ADR 0017).

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

use std::time::{Duration, Instant};

use sat_term::{
    Event, Screen,
    activity::{Activity, State},
};

/// One chunk of a recording: (time in ms, bytes).
type Chunk = (u64, Vec<u8>);

/// The chunks of a recording.
type Chunks = Vec<Chunk>;

fn load(name: &str) -> (Chunks, (u16, u16)) {
    let dir = common::fixtures().join("pty");
    let bytes = std::fs::read(dir.join(format!("{name}.bin"))).expect("fixture");
    let timing = std::fs::read_to_string(dir.join(format!("{name}.bin.timing"))).expect("timing");
    let meta = std::fs::read_to_string(dir.join(format!("{name}.bin.meta"))).expect("meta");
    let number = |key: &str| -> u16 {
        meta.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(" = "))
            .expect("meta key")
            .parse()
            .expect("number")
    };
    let mut chunks = Vec::new();
    let mut at = 0;
    for line in timing.lines() {
        let (ms, len) = line.split_once(' ').expect("timing line");
        let len: usize = len.parse().expect("length");
        chunks.push((
            ms.parse().expect("ms"),
            bytes
                .get(at..at + len)
                .expect("timing within file")
                .to_vec(),
        ));
        at += len;
    }
    assert_eq!(at, bytes.len(), "the timing covers the file");
    (chunks, (number("cols"), number("rows")))
}

/// Replays `chunks` with the program status reports (OSC 7501). Returns the
/// state changes as (ms, state): after each chunk and at each deadline in
/// between, one entry per change.
fn replay(chunks: &[Chunk], size: (u16, u16)) -> Vec<(u64, Option<State>)> {
    replay_with(chunks, size, true)
}

/// As [`replay`]; with `reports` false the program status events are
/// dropped, so that only output, bells and notifications act.
fn replay_with(chunks: &[Chunk], size: (u16, u16), reports: bool) -> Vec<(u64, Option<State>)> {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut screen = Screen::new(size.0, size.1).expect("screen");
    let mut activity = Activity::new(false);
    let mut changes: Vec<(u64, Option<State>)> = Vec::new();
    let mut note = |ms: u64, state: Option<State>| {
        if changes.last().is_none_or(|(_, s)| *s != state) {
            changes.push((ms, state));
        }
    };
    let mut last = 0;
    for (ms, bytes) in chunks {
        drain_deadlines(&activity, start, &mut last, Some(*ms), &mut note);
        let now = at(*ms);
        screen.feed(bytes);
        activity.on_output(bytes.len(), now);
        for event in screen.take_events() {
            if !reports && matches!(event, Event::ProgramStatus { .. }) {
                continue;
            }
            activity.on_event(&event, now);
        }
        activity.observe_program(true, now);
        let _ = screen.take_replies();
        last = *ms;
        note(*ms, activity.state(now));
    }
    drain_deadlines(&activity, start, &mut last, None, &mut note);
    changes
}

/// Walks the deadlines of `activity` that come before `until` ms (all of
/// them for `None`): sets `last` to the time of each and gives the state
/// then to `note`. `start` is the fake clock's time zero.
fn drain_deadlines(
    activity: &Activity,
    start: Instant,
    last: &mut u64,
    until: Option<u64>,
    note: &mut impl FnMut(u64, Option<State>),
) {
    let at = |ms: u64| start + Duration::from_millis(ms);
    while let Some(d) = activity.next_deadline(at(*last)) {
        let dms = u64::try_from(d.duration_since(start).as_millis()).expect("ms");
        if until.is_some_and(|u| dms >= u) {
            break;
        }
        *last = dms;
        note(dms, activity.state(at(dms)));
    }
}

/// The index of the first chunk that holds `needle`.
fn chunk_with(chunks: &[Chunk], needle: &[u8]) -> usize {
    chunks
        .iter()
        .position(|(_, b)| b.windows(needle.len()).any(|w| w == needle))
        .unwrap_or_else(|| panic!("no chunk with {needle:?}"))
}

/// The state that holds after the change list entry at or before `ms`.
fn state_at(changes: &[(u64, Option<State>)], ms: u64) -> Option<State> {
    changes
        .iter()
        .take_while(|(t, _)| *t <= ms)
        .last()
        .and_then(|(_, s)| *s)
}

#[test]
fn claude_code_trust_prompt_and_turn() {
    let (chunks, size) = load("claude-code-trust");
    assert_eq!(size, (100, 30));
    let changes = replay(&chunks, size);
    // What the replay gives (times in ms). Output alone gives working for
    // 5 s, so the working periods between the reports are expected: at the
    // start (output before the report), after the answer to the prompt
    // (the redraw), and during the turn.
    assert_eq!(
        changes,
        [
            (75, Some(State::Working)),
            (81, Some(State::NeedsYou)),
            (2089, Some(State::Working)),
            (8438, None),
            (10100, Some(State::Working)),
            (12651, Some(State::Done)),
            (75464, Some(State::NeedsYou)),
        ]
    );
    let ms = |needle: &[u8]| chunks.get(chunk_with(&chunks, needle)).expect("chunk").0;
    // Needs you from the blocked report until the prompt is answered.
    assert_eq!(ms(b"state=blocked"), 81);
    assert_eq!(
        state_at(&changes, ms(b"state=blocked")),
        Some(State::NeedsYou)
    );
    assert_eq!(
        state_at(&changes, ms(b"state=clear") - 1),
        Some(State::NeedsYou)
    );
    assert_ne!(
        state_at(&changes, ms(b"state=clear")),
        Some(State::NeedsYou)
    );
    // Working during the turn (the request and the working report), done
    // only at the chunk with the done report.
    let working = ms(b"state=working");
    let done = ms(b"state=done");
    assert_eq!(state_at(&changes, working), Some(State::Working));
    assert_eq!(state_at(&changes, done - 1), Some(State::Working));
    assert_eq!(state_at(&changes, done), Some(State::Done));
    // Done stays (hidden shell, program running) until the notification.
    let notify = ms(b"\x1b]777;notify;");
    assert_eq!(state_at(&changes, notify - 1), Some(State::Done));
    assert_eq!(state_at(&changes, notify), Some(State::NeedsYou));
    assert_eq!(changes.last().map(|c| c.1), Some(Some(State::NeedsYou)));
}

#[test]
fn scrubbed_fixture_replays_in_any_chunking() {
    let (chunks, size) = load("claude-code-trust");
    let bytes: Vec<u8> = chunks.iter().flat_map(|(_, b)| b.clone()).collect();
    for size_of_chunk in [bytes.len(), 4093, 7, 1] {
        let rechunked: Chunks = bytes
            .chunks(size_of_chunk)
            .enumerate()
            .map(|(i, b)| (u64::try_from(i).expect("index") * 10, b.to_vec()))
            .collect();
        let changes = replay(&rechunked, size);
        assert_eq!(changes.last().map(|c| c.1), Some(Some(State::NeedsYou)));
        if size_of_chunk <= 7 {
            // Small chunks keep every step visible: the working start, the
            // blocked interval (needs you), the turn, done, and the idle
            // notification.
            let states: Vec<_> = changes.iter().map(|c| c.1).collect();
            assert_eq!(
                states,
                [
                    Some(State::Working),
                    Some(State::NeedsYou),
                    Some(State::Working),
                    Some(State::Done),
                    Some(State::NeedsYou),
                ],
                "chunks of {size_of_chunk}"
            );
        }
    }
}

#[test]
fn reports_matter() {
    let (chunks, size) = load("claude-code-trust");
    let with = replay(&chunks, size);
    let without = replay_with(&chunks, size, false);
    // Without the OSC 7501 reports only output and the notification act:
    // no needs you for the trust prompt, no done after the turn.
    assert_eq!(
        without,
        [
            (75, Some(State::Working)),
            (8438, None),
            (10100, Some(State::Working)),
            (17652, None),
            (75464, Some(State::NeedsYou)),
        ]
    );
    // The reports act exactly in these places.
    for ms in [81, 1000, 2088] {
        assert_eq!(state_at(&with, ms), Some(State::NeedsYou), "with, {ms}");
        assert_eq!(
            state_at(&without, ms),
            Some(State::Working),
            "without, {ms}"
        );
    }
    for ms in [12651, 13000, 17651, 17652, 30000, 75463] {
        assert_eq!(state_at(&with, ms), Some(State::Done), "with, {ms}");
        assert_ne!(state_at(&without, ms), Some(State::Done), "without, {ms}");
    }
    assert_eq!(state_at(&without, 30000), None);
    // The idle notification (OSC 777) gives needs you in both.
    assert_eq!(state_at(&with, 75464), Some(State::NeedsYou));
    assert_eq!(state_at(&without, 75464), Some(State::NeedsYou));
    // Outside those places the two agree.
    for ms in [100, 8438, 9000, 10100, 12000] {
        let in_block = (81..2089).contains(&ms);
        assert_eq!(
            state_at(&with, ms) == state_at(&without, ms),
            !in_block,
            "{ms}"
        );
    }
}
