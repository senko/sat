//! Live-instance counters: how many terminals and terminal views exist
//! now. The automation method `LiveObjects` reports them (with
//! `sat_term::live_sessions`), so that tests can check that a closed or
//! ended shell frees its terminal, its view and its PTY (ADR 0014
//! addendum "Lifetimes").
//!
//! A counted object holds a [`Token`]: created with the object, dropped
//! with it. The cost is one atomic add and one atomic subtract per object.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The terminals ([`crate::terminal::Terminal`] states) that exist now.
pub(crate) static TERMINALS: AtomicUsize = AtomicUsize::new(0);
/// The terminal views ([`crate::view::TerminalView`]) that exist now.
pub(crate) static VIEWS: AtomicUsize = AtomicUsize::new(0);

/// Counts one object in a counter while the token exists.
pub(crate) struct Token(&'static AtomicUsize);

impl Token {
    /// Adds one to `counter`; the drop of the token takes it away.
    pub(crate) fn new(counter: &'static AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self(counter)
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The value of `counter` now.
pub(crate) fn count(counter: &AtomicUsize) -> usize {
    counter.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_counts_while_it_exists() {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let a = Token::new(&COUNTER);
        let b = Token::new(&COUNTER);
        assert_eq!(count(&COUNTER), 2);
        drop(a);
        assert_eq!(count(&COUNTER), 1);
        drop(b);
        assert_eq!(count(&COUNTER), 0);
    }
}
