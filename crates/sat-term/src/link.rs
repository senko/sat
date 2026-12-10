//! Finding the link under the pointer, and checking a link before it is
//! opened (ADR 0019).
//!
//! Two kinds of links exist:
//!
//! - OSC 8 hyperlinks, which a program writes around some text
//!   (<https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda>).
//!   libghostty-vt stores the URI per cell. It does not check the URI bytes,
//!   and it has no getter for the `id` parameter.
//! - Plain-text URLs (`http://`, `https://`, `mailto:`, `file:`), found by a
//!   hand-written scanner on the logical line under the pointer.
//!
//! [`Screen::link_at`] returns the link under a pointer position, and the
//! cells to underline. [`check_open`] is the policy that decides whether a
//! target may be opened. [`display_target`] makes a target safe to show.
//!
//! All reads go through the engine's grid references on the viewport, so
//! the work depends on neither the length of a line nor the size of the
//! scrollback. A logical line that continues above or below the viewport is
//! not read beyond the viewport: a candidate that touches the viewport edge
//! while the line continues there is no link, so a target is never cut.

use std::fmt::Write as _;

use libghostty_vt::{
    Terminal,
    grid_ref::GridRef,
    point::{Coordinate, Point},
    screen::{Cell, CellWide},
};

use crate::{Screen, selection::Pointer};

/// The longest link target, in bytes. A longer target is not a link.
pub const MAX_TARGET_BYTES: usize = 2083;

/// The most cells that a target of [`MAX_TARGET_BYTES`] characters can take
/// (a wide character takes two).
const MAX_TARGET_CELLS: usize = 2 * MAX_TARGET_BYTES;

/// The most rows that the underline of an OSC 8 link spans in each
/// direction from the pointer.
const MAX_EXTENT_ROWS: usize = 256;

/// The URL prefixes that plain-text matching knows (ASCII case-insensitive).
const PREFIXES: [&str; 4] = ["http://", "https://", "mailto:", "file:"];

/// What a link came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// An OSC 8 hyperlink that a program wrote.
    Osc8,
    /// A URL in the text.
    Plain,
}

/// The cells of a link on one viewport row: the columns `first_col` to
/// `last_col`, both inclusive. A wide character contributes both its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The viewport row, from 0 at the top.
    pub row: u16,
    /// The first column of the span.
    pub first_col: u16,
    /// The last column of the span.
    pub last_col: u16,
}

/// A link under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The target: not empty, valid UTF-8, no control characters, at most
    /// [`MAX_TARGET_BYTES`] bytes. Not yet checked by [`check_open`].
    pub target: String,
    /// Where the link came from.
    pub kind: LinkKind,
    /// The visible cells to underline, in reading order, at most one span
    /// per row.
    pub spans: Vec<Span>,
}

impl Screen {
    /// The link under `p` (pixels, same origin and unit as the selection),
    /// `None` when there is none. A position outside the grid or not finite
    /// has no link; the position is not clamped.
    ///
    /// An OSC 8 hyperlink on the cell wins; its text is not matched as a
    /// plain URL. An OSC 8 target that is not valid is no link either.
    pub fn link_at(&self, p: Pointer) -> Option<Link> {
        let (col, row) = self.cell_at(p)?;
        let grid = Grid {
            term: &self.terminal,
            cols: self.cols(),
            rows: self.rows(),
        };
        let mut buf = Vec::new();
        match grid.uri_at(col, row, &mut buf) {
            UriRead::Link(target) => {
                let target = valid_target(&target)?;
                let spans = grid.osc8_spans(col, row, target.as_bytes(), &mut buf);
                Some(Link {
                    target,
                    kind: LinkKind::Osc8,
                    spans,
                })
            }
            UriRead::None => grid.plain_link(col, row),
            UriRead::Unreadable => None,
        }
    }

    /// The cell under `p` without clamping.
    fn cell_at(&self, p: Pointer) -> Option<(u16, u16)> {
        if !p.x.is_finite() || !p.y.is_finite() || p.x < 0.0 || p.y < 0.0 {
            return None;
        }
        let (cw, ch) = self.cell_px().unwrap_or((1, 1));
        let col = (p.x / f64::from(cw.max(1))).floor();
        let row = (p.y / f64::from(ch.max(1))).floor();
        if col >= f64::from(self.cols()) || row >= f64::from(self.rows()) {
            return None;
        }
        // Both are in 0..cols and 0..rows: the casts are exact.
        Some((col as u16, row as u16))
    }
}

/// `target` as a link target: strict UTF-8, not empty, no control
/// characters (C0, DEL, C1), at most [`MAX_TARGET_BYTES`] bytes.
fn valid_target(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_TARGET_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text.to_owned())
}

/// The result of reading the OSC 8 URI of a cell.
enum UriRead {
    /// The cell has no hyperlink.
    None,
    /// The cell has a hyperlink with these URI bytes.
    Link(Vec<u8>),
    /// The engine could not say.
    Unreadable,
}

/// Read access to the viewport cells.
struct Grid<'t> {
    term: &'t Terminal<'static>,
    cols: u16,
    rows: u16,
}

impl<'t> Grid<'t> {
    fn gref(&self, col: u16, row: u16) -> Option<GridRef<'t>> {
        self.term
            .grid_ref(Point::Viewport(Coordinate {
                x: col,
                y: u32::from(row),
            }))
            .ok()
    }

    fn cell(&self, col: u16, row: u16) -> Option<Cell> {
        self.gref(col, row)?.cell().ok()
    }

    /// `(wrapped, continuation)` of a row: it continues on the next row,
    /// it continues the previous one.
    fn row_flags(&self, row: u16) -> (bool, bool) {
        let Some(r) = self.gref(0, row).and_then(|g| g.row().ok()) else {
            return (false, false);
        };
        (
            r.is_wrapped().unwrap_or(false),
            r.is_wrap_continuation().unwrap_or(false),
        )
    }

    /// Reads the OSC 8 URI of a cell into `buf`.
    fn uri_at(&self, col: u16, row: u16, buf: &mut Vec<u8>) -> UriRead {
        let Some(cell) = self.cell(col, row) else {
            return UriRead::Unreadable;
        };
        // The right half of a wide character belongs to its left half.
        let (col, cell) = match cell.wide() {
            Ok(CellWide::SpacerTail) if col > 0 => match self.cell(col - 1, row) {
                Some(left) => (col - 1, left),
                None => return UriRead::Unreadable,
            },
            _ => (col, cell),
        };
        match cell.has_hyperlink() {
            Ok(true) => {}
            Ok(false) => return UriRead::None,
            Err(_) => return UriRead::Unreadable,
        }
        let Some(gref) = self.gref(col, row) else {
            return UriRead::Unreadable;
        };
        match read_uri(&gref, buf) {
            Some(0) => UriRead::None,
            Some(n) => UriRead::Link(buf.get(..n).unwrap_or_default().to_vec()),
            None => UriRead::Unreadable,
        }
    }

    /// Tells whether the cell holds the OSC 8 link `target`.
    fn member(&self, col: u16, row: u16, target: &[u8], buf: &mut Vec<u8>) -> bool {
        let Some(cell) = self.cell(col, row) else {
            return false;
        };
        let (col, cell) = match cell.wide() {
            Ok(CellWide::SpacerHead) => return false,
            Ok(CellWide::SpacerTail) if col > 0 => match self.cell(col - 1, row) {
                Some(left) => (col - 1, left),
                None => return false,
            },
            _ => (col, cell),
        };
        if !cell.has_hyperlink().unwrap_or(false) {
            return false;
        }
        let Some(gref) = self.gref(col, row) else {
            return false;
        };
        read_uri(&gref, buf).is_some_and(|n| buf.get(..n) == Some(target))
    }

    /// A cell without text or with a space. A spacer head (the end of a row
    /// where a wide character wrapped) is blank.
    fn blank(&self, col: u16, row: u16) -> bool {
        let Some(cell) = self.cell(col, row) else {
            return false;
        };
        match cell.wide() {
            Ok(CellWide::SpacerHead) => true,
            Ok(CellWide::SpacerTail) | Err(_) => false,
            Ok(_) => !cell.has_text().unwrap_or(true) || cell.codepoint().is_ok_and(|c| c == ' '),
        }
    }

    /// The columns of the cells of the link `target` that are connected to
    /// `col` on its row.
    fn run(&self, col: u16, row: u16, target: &[u8], buf: &mut Vec<u8>) -> (u16, u16) {
        let (mut first, mut last) = (col, col);
        while first > 0 && self.member(first - 1, row, target, buf) {
            first -= 1;
        }
        while last + 1 < self.cols && self.member(last + 1, row, target, buf) {
            last += 1;
        }
        (first, last)
    }

    /// The first column of `cols` (in the order given) where the link is,
    /// when only blank cells come before it.
    fn first_member(
        &self,
        row: u16,
        cols: impl Iterator<Item = u16>,
        target: &[u8],
        buf: &mut Vec<u8>,
    ) -> Option<u16> {
        for c in cols {
            if self.member(c, row, target, buf) {
                return Some(c);
            }
            if !self.blank(c, row) {
                return None;
            }
        }
        None
    }

    /// The cells to underline for the OSC 8 link `target` under `(col, row)`:
    /// the cells with the same URI that connect in reading order. On a row
    /// the cells must touch. Across a row end the link continues when the
    /// rest of the row after the link and the start of the next row before
    /// the link are blank. Only visible rows count. (The engine has no
    /// getter for the link `id`: two different links with the same URI that
    /// touch look like one.)
    fn osc8_spans(&self, col: u16, row: u16, target: &[u8], buf: &mut Vec<u8>) -> Vec<Span> {
        let (first, last) = self.run(col, row, target, buf);
        let mut spans = vec![Span {
            row,
            first_col: first,
            last_col: last,
        }];
        // Downwards.
        let (mut r, mut end) = (row, last);
        for _ in 0..MAX_EXTENT_ROWS {
            let next = r + 1;
            if next >= self.rows || !(end + 1..self.cols).all(|c| self.blank(c, r)) {
                break;
            }
            let Some(c) = self.first_member(next, 0..self.cols, target, buf) else {
                break;
            };
            let (f, l) = self.run(c, next, target, buf);
            spans.push(Span {
                row: next,
                first_col: f,
                last_col: l,
            });
            (r, end) = (next, l);
        }
        // Upwards.
        let (mut r, mut start) = (row, first);
        for _ in 0..MAX_EXTENT_ROWS {
            if r == 0 || !(0..start).all(|c| self.blank(c, r)) {
                break;
            }
            let prev = r - 1;
            let Some(c) = self.first_member(prev, (0..self.cols).rev(), target, buf) else {
                break;
            };
            let (f, l) = self.run(c, prev, target, buf);
            spans.insert(
                0,
                Span {
                    row: prev,
                    first_col: f,
                    last_col: l,
                },
            );
            (r, start) = (prev, f);
        }
        spans
    }

    /// The plain-text URL under `(col, row)`.
    fn plain_link(&self, col: u16, row: u16) -> Option<Link> {
        let line = self.logical_line(row)?;
        let unit = line
            .units
            .iter()
            .position(|u| u.row == row && u.col <= col && col < u.col + u.width)?;
        let chars_of = |u: usize| {
            let from = line.units.get(u).map_or(line.chars.len(), |x| x.first_char);
            let to = line
                .units
                .get(u + 1)
                .map_or(line.chars.len(), |x| x.first_char);
            from..to
        };
        let pointer = chars_of(unit);
        let (start, end) = find_url(&line.chars, pointer, line.start_cut, line.end_cut)?;
        let target: String = line.chars.get(start..end)?.iter().collect();
        let first_unit = *line.owner.get(start)?;
        let last_unit = *line.owner.get(end - 1)?;
        let mut spans: Vec<Span> = Vec::new();
        for u in line.units.get(first_unit..=last_unit)? {
            let last_col = u.col + u.width - 1;
            match spans.last_mut() {
                Some(s) if s.row == u.row => s.last_col = last_col,
                _ => spans.push(Span {
                    row: u.row,
                    first_col: u.col,
                    last_col,
                }),
            }
        }
        Some(Link {
            target,
            kind: LinkKind::Plain,
            spans,
        })
    }

    /// The text of the logical line that contains `row`: the soft-wrapped
    /// rows joined, limited to the viewport and to the rows that a target
    /// that contains the pointer can reach (see [`MAX_TARGET_CELLS`]).
    fn logical_line(&self, row: u16) -> Option<Line> {
        let reach = MAX_TARGET_CELLS / usize::from(self.cols.max(1)) + 2;
        let mut top = row;
        let mut steps = 0;
        while top > 0 && steps < reach && self.row_flags(top).1 {
            top -= 1;
            steps += 1;
        }
        // The line continues above the first row that was read.
        let start_cut = self.row_flags(top).1;
        let mut bottom = row;
        steps = 0;
        while bottom + 1 < self.rows && steps < reach && self.row_flags(bottom).0 {
            bottom += 1;
            steps += 1;
        }
        let end_cut = self.row_flags(bottom).0;
        let mut line = Line {
            chars: Vec::new(),
            owner: Vec::new(),
            units: Vec::new(),
            start_cut,
            end_cut,
        };
        let mut graphemes = ['\0'; 16];
        for r in top..=bottom {
            for c in 0..self.cols {
                let gref = self.gref(c, r)?;
                let cell = gref.cell().ok()?;
                let width = match cell.wide() {
                    Ok(CellWide::SpacerTail | CellWide::SpacerHead) => continue,
                    Ok(CellWide::Wide) => 2,
                    _ => 1,
                };
                let unit = line.units.len();
                line.units.push(Unit {
                    row: r,
                    col: c,
                    width: width.min(self.cols - c),
                    first_char: line.chars.len(),
                });
                let mut text = if cell.has_text().unwrap_or(false) {
                    match gref.graphemes(&mut graphemes) {
                        Ok(n) if n > 0 => graphemes.get(..n).unwrap_or_default().to_vec(),
                        _ => vec![cell.codepoint().unwrap_or(' ')],
                    }
                } else {
                    vec![' ']
                };
                if text.is_empty() {
                    text.push(' ');
                }
                line.owner.extend(text.iter().map(|_| unit));
                line.chars.extend(text);
            }
        }
        Some(line)
    }
}

/// Reads the URI of the cell at `gref` into `buf`; `Some(len)` (0 when the
/// cell has no hyperlink), `None` on an engine error.
fn read_uri(gref: &GridRef<'_>, buf: &mut Vec<u8>) -> Option<usize> {
    // The engine limits an OSC 8 sequence to 2048 bytes.
    if buf.len() < 2560 {
        buf.resize(2560, 0);
    }
    match gref.hyperlink_uri(buf) {
        Ok(n) => Some(n),
        Err(libghostty_vt::Error::OutOfSpace { required }) if required <= 1 << 20 => {
            buf.resize(required, 0);
            gref.hyperlink_uri(buf).ok()
        }
        Err(_) => None,
    }
}

/// One cell (or a wide character) of a logical line.
struct Unit {
    row: u16,
    col: u16,
    /// 1 or 2 cells.
    width: u16,
    /// The index of its first character in [`Line::chars`].
    first_char: usize,
}

/// The text of a logical line, with the cells that its characters came from.
struct Line {
    chars: Vec<char>,
    /// The index in `units` of the cell of each character.
    owner: Vec<usize>,
    units: Vec<Unit>,
    /// The line continues above the first row that was read.
    start_cut: bool,
    /// The line continues below the last row that was read.
    end_cut: bool,
}

/// Tells whether `c` ends a URL.
fn ends_url(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '"' | '\'' | '<' | '>' | '`')
        // Box-drawing and block characters: the frames of TUI programs.
        || ('\u{2500}'..='\u{259F}').contains(&c)
}

/// The length of the URL prefix at `chars[at..]`, if there is one that is
/// not the tail of a longer scheme name.
fn prefix_at(chars: &[char], at: usize) -> Option<usize> {
    if let Some(&before) = at.checked_sub(1).and_then(|i| chars.get(i))
        && (before.is_ascii_alphanumeric() || matches!(before, '+' | '-' | '.'))
    {
        return None;
    }
    PREFIXES.iter().find_map(|p| {
        let n = p.len();
        let have = chars.get(at..at + n)?;
        have.iter()
            .zip(p.chars())
            .all(|(a, b)| a.eq_ignore_ascii_case(&b))
            .then_some(n)
    })
}

/// Finds the URL that contains a character of `pointer` (a range of
/// indices into `chars`). Returns its character range.
///
/// `start_cut` and `end_cut` tell that `chars` does not begin or end at the
/// real start or end of the line. A candidate that touches a cut edge is
/// not a link, because its real extent is unknown. After a start cut, the
/// first run of URL characters can be the tail of a URL that starts above
/// the cut, so no URL starts inside it (`https://a.org/?r=http://b.org/x`
/// cut after `r=` must not give `http://b.org/x`).
fn find_url(
    chars: &[char],
    pointer: std::ops::Range<usize>,
    start_cut: bool,
    end_cut: bool,
) -> Option<(usize, usize)> {
    let mut i = if start_cut {
        chars.iter().position(|&c| ends_url(c))?
    } else {
        0
    };
    while i < chars.len() && i < pointer.end {
        let Some(plen) = prefix_at(chars, i) else {
            i += 1;
            continue;
        };
        let mut raw_end = i + plen;
        while chars.get(raw_end).is_some_and(|&c| !ends_url(c)) {
            raw_end += 1;
        }
        let end = trim_end(chars, i + plen, raw_end);
        let cut = raw_end == chars.len() && end_cut;
        if end > i + plen && end > pointer.start && !cut {
            let bytes: usize = chars.get(i..end)?.iter().map(|c| c.len_utf8()).sum();
            return (bytes <= MAX_TARGET_BYTES).then_some((i, end));
        }
        i = raw_end.max(i + 1);
    }
    None
}

/// Trims the end of the URL `chars[from..end]`, repeatedly: one of `. , : ;
/// ! ?`, a `)` or `]` that has no opening partner in the URL.
fn trim_end(chars: &[char], from: usize, mut end: usize) -> usize {
    let url = chars.get(from..end).unwrap_or_default();
    let count = |c: char| url.iter().filter(|&&x| x == c).count();
    let (mut parens, mut brackets) = ((count('('), count(')')), (count('['), count(']')));
    while end > from {
        match chars.get(end - 1) {
            Some('.' | ',' | ':' | ';' | '!' | '?') => {}
            Some(')') if parens.1 > parens.0 => parens.1 -= 1,
            Some(']') if brackets.1 > brackets.0 => brackets.1 -= 1,
            _ => break,
        }
        end -= 1;
    }
    end
}

/// Why [`check_open`] refused a target. The text is for a log message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The target is empty, too long, or has a control character.
    #[error("the target is empty, too long or has a control character")]
    Malformed,
    /// The target has no scheme (this also stops a target that starts with
    /// `-` from becoming an option of a program).
    #[error("the target has no URL scheme")]
    NoScheme,
    /// The scheme is not on the list.
    #[error("the scheme {0:?} is not allowed (http, https, mailto and local file are)")]
    Scheme(String),
    /// An `http` or `https` URL without `//` and a host, or a `mailto` URL
    /// without an address.
    #[error("the URL has no host or address")]
    NoHost,
    /// A `file:` URL names another host (or has a port or user info).
    #[error("the file URL names the host {0:?}, not this one")]
    FileHost(String),
    /// A `file:` URL without an absolute path.
    #[error("the file URL has no absolute path")]
    FilePath,
}

/// The policy for opening a link target, for the default application and
/// the configured command alike. Allowed: `http` and `https` with `//` and
/// a host, `mailto` with an address (the scheme in any case), and `file`
/// with no authority (`file:/p`), an empty one (`file:///p`), `localhost`
/// or `local_host` (ASCII case-insensitive, the whole authority: a port or
/// user info is refused). Everything else is refused, including a target
/// without a scheme.
pub fn check_open(target: &str, local_host: Option<&str>) -> Result<(), Refused> {
    if target.is_empty() || target.len() > MAX_TARGET_BYTES || target.chars().any(char::is_control)
    {
        return Err(Refused::Malformed);
    }
    let (scheme, rest) = target.split_once(':').ok_or(Refused::NoScheme)?;
    let mut chars = scheme.chars();
    let valid_scheme = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return Err(Refused::NoScheme);
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => match rest.strip_prefix("//") {
            Some(after) if !after.is_empty() && !after.starts_with(['/', '?', '#']) => Ok(()),
            _ => Err(Refused::NoHost),
        },
        "mailto" if rest.is_empty() => Err(Refused::NoHost),
        "mailto" => Ok(()),
        "file" => {
            let path = match rest.strip_prefix("//") {
                Some(after) => {
                    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
                    let (authority, path) = after.split_at(end);
                    let local = authority.is_empty()
                        || authority.eq_ignore_ascii_case("localhost")
                        || local_host
                            .is_some_and(|h| !h.is_empty() && authority.eq_ignore_ascii_case(h));
                    if !local {
                        return Err(Refused::FileHost(authority.to_owned()));
                    }
                    path
                }
                None => rest,
            };
            if path.starts_with('/') {
                Ok(())
            } else {
                Err(Refused::FilePath)
            }
        }
        other => Err(Refused::Scheme(other.to_owned())),
    }
}

/// The host name of this machine, for [`check_open`].
pub fn local_host_name() -> Option<String> {
    let name = rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned();
    (!name.is_empty()).then_some(name)
}

/// `target` for a tooltip: characters that are invisible or that change the
/// text direction appear as `\u{XXXX}`, and a backslash as `\\`, so that
/// the text `\u{202E}` in a target does not look like an escaped character.
pub fn display_target(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    for c in target.chars() {
        if c == '\\' {
            out.push_str("\\\\");
        } else if is_hidden(c) {
            let _ = write!(out, "\\u{{{:04X}}}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// Tells whether `c` is invisible or changes the text direction.
fn is_hidden(c: char) -> bool {
    (c.is_whitespace() && c != ' ')
        || c.is_control()
        || matches!(
            u32::from(c),
            0x00AD
                | 0x034F
                | 0x061C
                | 0x115F
                | 0x1160
                | 0x17B4
                | 0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x2028..=0x202E
                | 0x2060..=0x2064
                | 0x2066..=0x206F
                | 0x2800
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF9..=0xFFFB
                | 0xE0000..=0xE007F
                | 0xE0100..=0xE01EF
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of `cols` x `rows` with 10 x 20 pixel cells.
    fn screen(cols: u16, rows: u16) -> Screen {
        let mut screen = Screen::new(cols, rows).unwrap();
        screen.resize(cols, rows, 10, 20).unwrap();
        screen
    }

    fn at(col: u16, row: u16) -> Pointer {
        Pointer {
            x: f64::from(col) * 10.0 + 5.0,
            y: f64::from(row) * 20.0 + 10.0,
        }
    }

    fn span(row: u16, first_col: u16, last_col: u16) -> Span {
        Span {
            row,
            first_col,
            last_col,
        }
    }

    /// The plain-text target under column `col` of row 0 of a wide screen
    /// that shows `text`.
    fn plain(text: &str, col: u16) -> Option<String> {
        let mut s = screen(100, 3);
        s.feed(text.as_bytes());
        s.link_at(at(col, 0)).map(|l| {
            assert_eq!(l.kind, LinkKind::Plain);
            l.target
        })
    }

    #[test]
    fn plain_urls_and_trailing_punctuation() {
        let cases: &[(&str, Option<&str>)] = &[
            ("see https://example.com/a.", Some("https://example.com/a")),
            ("https://example.com/a,", Some("https://example.com/a")),
            ("https://example.com/a?!;:", Some("https://example.com/a")),
            ("(see https://example.com).", Some("https://example.com")),
            (
                "https://en.wikipedia.org/wiki/Rust_(programming_language)",
                Some("https://en.wikipedia.org/wiki/Rust_(programming_language)"),
            ),
            (
                "(https://en.wikipedia.org/wiki/Rust_(language))",
                Some("https://en.wikipedia.org/wiki/Rust_(language)"),
            ),
            ("http://[::1]:8000/", Some("http://[::1]:8000/")),
            ("http://[::1]:8000", Some("http://[::1]:8000")),
            ("[http://a.com/x]", Some("http://a.com/x")),
            ("\"https://a.com/x\"", Some("https://a.com/x")),
            ("'https://a.com/x'", Some("https://a.com/x")),
            ("<https://x>", Some("https://x")),
            ("`https://x.org/y`", Some("https://x.org/y")),
            ("| https://x.org/y |", Some("https://x.org/y")),
            ("\u{2502}https://x.org/y\u{2502}", Some("https://x.org/y")),
            ("xhttp://x.org", None),
            ("1http://x.org", None),
            ("a-http://x.org", None),
            ("http://", None),
            ("http://.", None),
            ("see http:// here", None),
            ("mailto:me@example.org", Some("mailto:me@example.org")),
            ("file:///tmp/a%20b.txt", Some("file:///tmp/a%20b.txt")),
            ("HTTPS://EXAMPLE.COM/X", Some("HTTPS://EXAMPLE.COM/X")),
            ("MailTo:a@b.c", Some("MailTo:a@b.c")),
            (
                "https://example.com/\u{e9}t\u{e9}/\u{65e5}",
                Some("https://example.com/\u{e9}t\u{e9}/\u{65e5}"),
            ),
            ("ftp://example.com", None),
            ("plain text only", None),
        ];
        for (text, expected) in cases {
            let col = expected
                .and_then(|e| text.find(e))
                .map_or(0, |b| text[..b].chars().count() + 1);
            let col = u16::try_from(col).unwrap();
            assert_eq!(plain(text, col).as_deref(), *expected, "{text:?}");
        }
    }

    #[test]
    fn every_cell_of_a_url_hits_and_the_cells_around_it_do_not() {
        let mut s = screen(40, 2);
        s.feed(b"go (https://a.org/x). ok");
        for col in 0..24 {
            let hit = s.link_at(at(col, 0));
            if (4..=18).contains(&col) {
                let link = hit.unwrap_or_else(|| panic!("col {col}"));
                assert_eq!(link.target, "https://a.org/x");
                assert_eq!(link.spans, [span(0, 4, 18)]);
            } else {
                assert_eq!(hit, None, "col {col}");
            }
        }
    }

    #[test]
    fn a_soft_wrapped_url_is_found_from_its_second_row() {
        let mut s = screen(20, 4);
        s.feed(b"x https://example.org/long/path/here ok");
        let link = s.link_at(at(3, 1)).expect("second row");
        assert_eq!(link.target, "https://example.org/long/path/here");
        assert_eq!(link.spans, [span(0, 2, 19), span(1, 0, 15)]);
        assert_eq!(s.link_at(at(10, 0)), Some(link));
        assert_eq!(s.link_at(at(17, 1)), None);
    }

    #[test]
    fn a_hard_line_break_does_not_join() {
        let mut s = screen(30, 4);
        s.feed(b"https://example.org/a\r\nb/c");
        assert_eq!(s.link_at(at(5, 0)).unwrap().target, "https://example.org/a");
        assert_eq!(s.link_at(at(0, 1)), None);
    }

    #[test]
    fn wide_characters_before_and_inside_the_url() {
        let mut s = screen(30, 2);
        s.feed("\u{65e5}\u{672c} https://a.org/\u{65e5}x".as_bytes());
        // Columns: 0-1, 2-3, space 4, URL from 5 ("https://a.org/" is 14).
        let link = s.link_at(at(5, 0)).unwrap();
        assert_eq!(link.target, "https://a.org/\u{65e5}x");
        assert_eq!(link.spans, [span(0, 5, 21)]);
        assert_eq!(s.link_at(at(4, 0)), None);
        // Both halves of the wide character in the URL.
        assert!(s.link_at(at(19, 0)).is_some());
        assert!(s.link_at(at(20, 0)).is_some());
        // Both halves of the wide characters before the URL.
        assert_eq!(s.link_at(at(1, 0)), None);
        assert_eq!(s.link_at(at(3, 0)), None);
    }

    #[test]
    fn a_wide_character_that_wraps_leaves_no_gap() {
        // The wide character does not fit in the last column: a spacer head
        // stays there, and the URL is joined without it.
        let mut s = screen(10, 3);
        s.feed("https://a.\u{65e5}b".as_bytes());
        let link = s.link_at(at(0, 0)).unwrap();
        assert_eq!(link.target, "https://a.\u{65e5}b");
        assert_eq!(s.link_at(at(1, 1)).unwrap(), link);
    }

    #[test]
    fn outside_the_grid_and_not_finite_positions_have_no_link() {
        let mut s = screen(20, 3);
        s.feed(b"https://a.org/x");
        let p = |x: f64, y: f64| Pointer { x, y };
        for (x, y) in [
            (-1.0, 5.0),
            (5.0, -1.0),
            (200.0, 5.0),
            (5.0, 60.0),
            (f64::NAN, 5.0),
            (5.0, f64::INFINITY),
            (f64::NEG_INFINITY, 0.0),
            (1.0e12, 1.0e12),
        ] {
            assert_eq!(s.link_at(p(x, y)), None, "{x} {y}");
        }
        assert!(s.link_at(p(0.0, 0.0)).is_some());
        assert!(s.link_at(p(199.9, 19.9)).is_none());
    }

    #[test]
    fn a_scrolled_back_viewport_is_hit_tested_where_it_is() {
        let mut s = screen(40, 3);
        s.feed(b"https://a.org/old\r\n");
        for i in 0..10 {
            s.feed(format!("line {i}\r\n").as_bytes());
        }
        assert_eq!(s.link_at(at(3, 0)), None);
        s.scroll_to_top();
        assert_eq!(s.link_at(at(3, 0)).unwrap().target, "https://a.org/old");
        s.scroll_to_bottom();
        assert_eq!(s.link_at(at(3, 0)), None);
    }

    #[test]
    fn a_url_that_continues_past_the_viewport_is_not_cut() {
        let none_visible = |s: &Screen| {
            for row in 0..s.rows() {
                for col in 0..s.cols() {
                    assert_eq!(s.link_at(at(col, row)), None, "{col} {row}");
                }
            }
        };
        // 3 rows of one URL in a 2-row viewport: the start is in the
        // scrollback, so the visible part is no link.
        let mut s = screen(20, 2);
        s.feed(b"https://a.org/aaaaaaaaaaaaaaaaaaaa/bbbbbbbbbbbbbbbbbbbbbb/c");
        none_visible(&s);
        // Scrolled up by one row, the end is below the viewport.
        s.scroll_rows(-1);
        none_visible(&s);
        // The same URL fits in a 3-row viewport.
        let mut s = screen(20, 3);
        s.feed(b"https://a.org/aaaaaaaaaaaaaaaaaaaa/bbbbbbbbbbbbbbbbbbbbbb/c");
        let link = s.link_at(at(3, 1)).expect("whole URL");
        assert_eq!(link.target.len(), 59);
        assert_eq!(link.spans.len(), 3);
        // A URL that starts after a space on a continuation row at the top
        // of the viewport is whole: its start is known.
        let mut s = screen(20, 2);
        s.feed(b"aaaaaaaaaaaaaaaaaaaa https://a.org/x   y");
        // 2 rows of text: row 0 is "aaaaaaaaaaaaaaaaaaaa", row 1 holds the
        // URL; the viewport still shows both. Push one row more.
        s.feed(b"\r\nz");
        assert_eq!(s.link_at(at(3, 0)).unwrap().target, "https://a.org/x");
        // A scheme inside the visible tail of a URL that starts in the
        // scrollback is no link: `http://b.org/x` is not the target.
        let mut s = screen(20, 2);
        s.feed(format!("https://a.org/?r={}=http://b.org/x", "a".repeat(52)).as_bytes());
        none_visible(&s);
    }

    #[test]
    fn a_url_over_the_length_limit_is_not_a_link() {
        let long = format!("https://a.org/{}", "a".repeat(MAX_TARGET_BYTES - 14));
        assert_eq!(long.len(), MAX_TARGET_BYTES);
        let mut s = screen(100, 40);
        s.feed(long.as_bytes());
        assert_eq!(s.link_at(at(5, 0)).unwrap().target, long);
        let mut s = screen(100, 40);
        s.feed(format!("{long}a").as_bytes());
        assert_eq!(s.link_at(at(5, 0)), None);
        assert_eq!(s.link_at(at(5, 20)), None);
    }

    #[test]
    fn a_very_long_wrapped_line_is_bounded() {
        let mut s = screen(80, 24);
        let line = format!("https://{}", "a".repeat(100_000));
        s.feed(line.as_bytes());
        for row in 0..24 {
            for col in 0..80 {
                assert_eq!(s.link_at(at(col, row)), None);
            }
        }
        // A short URL at the end of a long line is found: its start is
        // known, although the start of the line is far above the viewport.
        let mut s = screen(80, 24);
        s.feed(format!("{} https://a.org/x", "w".repeat(20_000)).as_bytes());
        let mut found = Vec::new();
        for row in 0..24 {
            for col in 0..80 {
                found.extend(s.link_at(at(col, row)).map(|l| l.target));
            }
        }
        assert!(found.iter().all(|t| t == "https://a.org/x"));
        assert_eq!(found.len(), 15);
    }

    #[test]
    fn osc8_extent_on_one_row() {
        let mut s = screen(30, 3);
        s.feed(b"ab \x1b]8;;https://a.org/\x07link\x1b]8;;\x07 cd");
        let link = s.link_at(at(4, 0)).unwrap();
        assert_eq!(link.kind, LinkKind::Osc8);
        assert_eq!(link.target, "https://a.org/");
        assert_eq!(link.spans, [span(0, 3, 6)]);
        assert_eq!(s.link_at(at(2, 0)), None);
        assert_eq!(s.link_at(at(7, 0)), None);
    }

    #[test]
    fn osc8_wins_over_a_url_in_its_text_and_may_be_any_text() {
        let mut s = screen(60, 3);
        s.feed(b"\x1b]8;;https://real.org/\x07https://fake.org/x\x1b]8;;\x07");
        let link = s.link_at(at(5, 0)).unwrap();
        assert_eq!(link.kind, LinkKind::Osc8);
        assert_eq!(link.target, "https://real.org/");
        assert_eq!(link.spans, [span(0, 0, 17)]);
    }

    #[test]
    fn osc8_extent_across_a_soft_wrap() {
        let mut s = screen(10, 4);
        s.feed(b"\x1b]8;;https://a.org/\x07abcdefghijklmno\x1b]8;;\x07 z");
        let link = s.link_at(at(2, 1)).unwrap();
        assert_eq!(link.spans, [span(0, 0, 9), span(1, 0, 4)]);
        assert_eq!(s.link_at(at(2, 0)).unwrap(), link);
    }

    #[test]
    fn osc8_extent_across_a_hard_break_with_indentation() {
        let mut s = screen(20, 4);
        s.feed(b"x \x1b]8;;https://a.org/\x07abc\r\n    def\x1b]8;;\x07\r\nzzz");
        // Indentation that was printed inside the link is part of it.
        let link = s.link_at(at(2, 0)).unwrap();
        assert_eq!(link.spans, [span(0, 2, 4), span(1, 0, 6)]);
        assert_eq!(s.link_at(at(5, 1)).unwrap(), link);
        // Indentation by cursor movement is not (the cells are empty).
        let mut s = screen(20, 4);
        s.feed(
            b"x \x1b]8;;https://a.org/\x07abc\r\n\x1b[4C\x1b]8;;https://a.org/\x07def\x1b]8;;\x07",
        );
        let link = s.link_at(at(2, 0)).unwrap();
        assert_eq!(link.spans, [span(0, 2, 4), span(1, 4, 6)]);
        assert_eq!(s.link_at(at(5, 1)).unwrap(), link);
        // Text before the link on the first row, or after it on a row that
        // is not the last, ends the extent.
        let mut s = screen(20, 4);
        s.feed(b"\x1b]8;;https://a.org/\x07abc\x1b]8;;\x07 q\r\n\x1b]8;;https://a.org/\x07def\x1b]8;;\x07");
        assert_eq!(s.link_at(at(1, 0)).unwrap().spans, [span(0, 0, 2)]);
    }

    #[test]
    fn two_adjacent_links_with_different_uris_stay_apart() {
        let mut s = screen(30, 2);
        s.feed(b"\x1b]8;;https://a.org/\x07aaa\x1b]8;;https://b.org/\x07bbb\x1b]8;;\x07");
        let a = s.link_at(at(1, 0)).unwrap();
        let b = s.link_at(at(4, 0)).unwrap();
        assert_eq!(
            (a.target.as_str(), &a.spans[..]),
            ("https://a.org/", &[span(0, 0, 2)][..])
        );
        assert_eq!(
            (b.target.as_str(), &b.spans[..]),
            ("https://b.org/", &[span(0, 3, 5)][..])
        );
    }

    #[test]
    fn osc8_with_wide_characters() {
        let mut s = screen(20, 2);
        s.feed("\x1b]8;;https://a.org/\x07\u{65e5}\u{672c}\x1b]8;;\x07x".as_bytes());
        for col in 0..4 {
            let link = s.link_at(at(col, 0)).unwrap_or_else(|| panic!("{col}"));
            assert_eq!(link.spans, [span(0, 0, 3)]);
        }
        assert_eq!(s.link_at(at(4, 0)), None);
    }

    #[test]
    fn invalid_osc8_targets_are_no_link() {
        let cases: &[&[u8]] = &[
            b"\x1b]8;;ht\xff\xfetp://a\x07text\x1b]8;;\x07",
            b"\x1b]8;;https://a.org/\xc2\x85x\x07text\x1b]8;;\x07",
            b"\x1b]8;;https://a.org/\xc2\x9fx\x07text\x1b]8;;\x07",
            b"\x1b]8;;https://a.org/\x7fx\x07text\x1b]8;;\x07",
            b"\x1b]8;id=x;\x07text\x1b]8;;\x07",
        ];
        for bytes in cases {
            let mut s = screen(30, 2);
            s.feed(bytes);
            for col in 0..4 {
                assert_eq!(s.link_at(at(col, 0)), None, "{bytes:?}");
            }
        }
        // An empty URI closes the link.
        let mut s = screen(30, 2);
        s.feed(b"\x1b]8;;\x07text");
        assert_eq!(s.link_at(at(1, 0)), None);
        // Too long for the engine (2048 bytes): the OSC is dropped.
        let mut s = screen(30, 2);
        let mut bytes = b"\x1b]8;;https://a.org/".to_vec();
        bytes.resize(3000, b'a');
        bytes.extend_from_slice(b"\x07text");
        s.feed(&bytes);
        assert_eq!(s.link_at(at(1, 0)), None);
    }

    #[test]
    fn an_osc8_target_at_the_limit() {
        let uri = format!("https://a.org/{}", "a".repeat(2000));
        let mut s = screen(30, 2);
        s.feed(format!("\x1b]8;;{uri}\x07text\x1b]8;;\x07").as_bytes());
        assert_eq!(s.link_at(at(1, 0)).unwrap().target, uri);
    }

    #[test]
    fn open_policy() {
        let host = Some("box");
        let ok = [
            "http://a.org",
            "https://a.org/x?y#z",
            "HTTPS://A.ORG",
            "mailto:a@b.c",
            "MAILTO:a@b.c",
            "file:/p",
            "file:///p",
            "file://localhost/p",
            "file://LOCALHOST/p",
            "file://box/p",
            "file://BOX/p",
            "FILE:///p",
            "file:///",
        ];
        for target in ok {
            assert_eq!(check_open(target, host), Ok(()), "{target}");
        }
        let refused = [
            ("", Refused::Malformed),
            ("--gpu-launcher=x", Refused::NoScheme),
            ("-x:y", Refused::NoScheme),
            ("example.org/x", Refused::NoScheme),
            ("/etc/passwd", Refused::NoScheme),
            ("1http://a", Refused::NoScheme),
            ("javascript:alert(1)", Refused::Scheme("javascript".into())),
            ("ssh://a", Refused::Scheme("ssh".into())),
            ("x-scheme:a", Refused::Scheme("x-scheme".into())),
            ("data:text/html,x", Refused::Scheme("data".into())),
            ("file://other/p", Refused::FileHost("other".into())),
            ("file://box:80/p", Refused::FileHost("box:80".into())),
            ("file://user@box/p", Refused::FileHost("user@box".into())),
            ("file://boxx/p", Refused::FileHost("boxx".into())),
            ("file:relative", Refused::FilePath),
            ("file://localhost", Refused::FilePath),
            ("http:", Refused::NoHost),
            ("https:x", Refused::NoHost),
            ("http://", Refused::NoHost),
            ("https:///x", Refused::NoHost),
            ("http://?q", Refused::NoHost),
            ("mailto:", Refused::NoHost),
            ("http://a\nb", Refused::Malformed),
            ("http://a\u{85}b", Refused::Malformed),
        ];
        for (target, why) in refused {
            assert_eq!(check_open(target, host), Err(why), "{target:?}");
        }
        assert!(check_open("file://box/p", None).is_err());
        assert!(check_open("file://box/p", Some("")).is_err());
        assert_eq!(
            check_open(&format!("http://{}", "a".repeat(MAX_TARGET_BYTES)), host),
            Err(Refused::Malformed)
        );
        // Every refusal has a message.
        assert_ne!(Refused::NoScheme.to_string(), "");
        assert!(local_host_name().is_some_and(|h| !h.is_empty()));
    }

    #[test]
    fn display_escapes_invisible_characters() {
        assert_eq!(display_target("https://a.org/x y"), "https://a.org/x y");
        assert_eq!(display_target("h\u{e9}llo/\u{65e5}"), "h\u{e9}llo/\u{65e5}");
        let hidden = [
            '\u{0}',
            '\u{7f}',
            '\u{85}',
            '\t',
            '\n',
            '\u{a0}',
            '\u{ad}',
            '\u{34f}',
            '\u{61c}',
            '\u{115f}',
            '\u{1160}',
            '\u{17b4}',
            '\u{17b5}',
            '\u{180b}',
            '\u{180f}',
            '\u{200b}',
            '\u{200f}',
            '\u{2028}',
            '\u{2029}',
            '\u{202a}',
            '\u{202e}',
            '\u{2060}',
            '\u{2064}',
            '\u{2066}',
            '\u{2069}',
            '\u{206a}',
            '\u{206f}',
            '\u{2800}',
            '\u{3000}',
            '\u{3164}',
            '\u{fe00}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{ffa0}',
            '\u{fff9}',
            '\u{fffb}',
            '\u{e0000}',
            '\u{e0001}',
            '\u{e007f}',
            '\u{e0100}',
            '\u{e01ef}',
        ];
        for c in hidden {
            let shown = display_target(&format!("a{c}b"));
            assert_eq!(shown, format!("a\\u{{{:04X}}}b", u32::from(c)), "{c:?}");
        }
        assert_eq!(display_target("\u{202e}gnp"), "\\u{202E}gnp");
        // The text of an escape is not an escape.
        assert_eq!(display_target("a\\u{202E}b"), "a\\\\u{202E}b");
        assert_eq!(display_target("a\u{e01f0}"), "a\u{e01f0}");
    }
}
