//! The config file: `~/.config/sat/config` (docs/config.md).
//!
//! The syntax follows Ghostty's config files
//! (<https://ghostty.org/docs/config>): one `key = value` per line, `#`
//! starts a comment line, blank lines are ignored, whitespace around key and
//! value is trimmed, and a value may be in double quotes. A repeated key:
//! the last one wins, except `palette`, which accumulates. An empty value
//! resets the key to its default (as in Ghostty).
//!
//! The file is untrusted input. [`parse`] never panics and never fails: it
//! returns the [`Config`] that it could build and a list of [`Diagnostic`]s,
//! one per problem. A line that has a problem does not change the result,
//! so the default applies for its key. The caller logs the diagnostics.
//! Caps: [`MAX_FILE_BYTES`], [`MAX_LINE_BYTES`], [`MAX_DIAGNOSTICS`].
//!
//! The XDG base directory rules for the location:
//! <https://specifications.freedesktop.org/basedir-spec/latest/>.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::files::{ReadProblem, read_regular_capped, xdg_file};

/// The largest config file that sat reads, in bytes. A larger file is
/// ignored as a whole.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

/// The longest line that sat reads, in bytes (without the line end). A
/// longer line is ignored.
pub const MAX_LINE_BYTES: usize = 4096;

/// The most diagnostics that [`parse`] returns. After that it adds one
/// [`DiagnosticKind::TooManyProblems`] and drops the rest.
pub const MAX_DIAGNOSTICS: usize = 100;

/// Font sizes in points that sat accepts, both ends included.
pub const FONT_SIZE_RANGE: (f32, f32) = (1.0, 200.0);

/// The largest `scrollback-lines` value.
pub const MAX_SCROLLBACK_LINES: usize = 1_000_000;

/// The largest `image-storage-limit` value, in bytes (4 GiB).
pub const MAX_IMAGE_STORAGE_LIMIT: u64 = 4 * 1024 * 1024 * 1024;

/// An sRGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

/// The shape of the cursor (`cursor-style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorStyle {
    /// A filled block.
    Block,
    /// A vertical bar at the left edge of the cell.
    Bar,
    /// A line at the bottom of the cell.
    Underline,
}

/// The settings of the config file. A field that the file does not set (or
/// sets wrongly) is `None` (`palette`: empty), and the caller applies its
/// default. All values in a `Config` are valid: they are in range.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    /// `font-family`: a font family name (a non-empty string).
    pub font_family: Option<String>,
    /// `font-size`: points, finite, in [`FONT_SIZE_RANGE`].
    pub font_size: Option<f32>,
    /// `background`: the default background color.
    pub background: Option<Rgb>,
    /// `foreground`: the default foreground color.
    pub foreground: Option<Rgb>,
    /// `palette`: overrides of palette entries, by index (0 to 255).
    pub palette: BTreeMap<u8, Rgb>,
    /// `cursor-style`: the default cursor shape.
    pub cursor_style: Option<CursorStyle>,
    /// `scrollback-lines`: 0 to [`MAX_SCROLLBACK_LINES`].
    pub scrollback_lines: Option<usize>,
    /// `image-storage-limit`: bytes of decoded images per screen, 0 to
    /// [`MAX_IMAGE_STORAGE_LIMIT`]. 0 turns images off.
    pub image_storage_limit: Option<u64>,
    /// `link-command`: the program that opens links instead of the GNOME
    /// default application.
    pub link_command: Option<LinkCommand>,
}

/// The most `%s` placeholders that a `link-command` may have in total. This
/// bounds the size of the argument vector.
pub const MAX_LINK_PLACEHOLDERS: usize = 8;

/// A validated `link-command`: a program and its arguments, split like a
/// POSIX shell splits words but without a shell and without any expansion.
/// It has at least one word, and the first word (the program) has no `%s`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCommand {
    words: Vec<String>,
}

impl LinkCommand {
    /// Splits and checks `value`. `None` for an unclosed quote, a trailing
    /// backslash, no words, an empty program, `%s` in the first word, or
    /// more than [`MAX_LINK_PLACEHOLDERS`] `%s` in total.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let words = split_words(value)?;
        let program = words.first().filter(|p| !p.is_empty())?;
        let placeholders: usize = words.iter().map(|w| w.matches("%s").count()).sum();
        if program.contains("%s") || placeholders > MAX_LINK_PLACEHOLDERS {
            return None;
        }
        Some(Self { words })
    }

    /// The program: a name on `PATH` or an absolute path.
    #[must_use]
    pub fn program(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    /// The argument vector for `target`, program first. Each `%s` in a word
    /// becomes `target`; `target` is never split or expanded again. When no
    /// word has `%s`, `target` is the last argument. A `%` not followed by
    /// `s` stays.
    #[must_use]
    pub fn args(&self, target: &str) -> Vec<String> {
        let mut out: Vec<String> = self.words.iter().map(|w| w.replace("%s", target)).collect();
        if !self.words.iter().any(|w| w.contains("%s")) {
            out.push(target.to_owned());
        }
        out
    }
}

/// Splits `text` into words like a POSIX shell: space and tab separate;
/// single quotes keep everything up to the next single quote; in double
/// quotes a backslash escapes only `"`, `\`, `$` and a backtick; outside
/// quotes a backslash escapes the next character. Nothing is expanded.
/// `None` for an unclosed quote or a trailing backslash.
fn split_words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => {
                            let next = chars.next()?;
                            if !matches!(next, '"' | '\\' | '$' | '`') {
                                word.push('\\');
                            }
                            word.push(next);
                        }
                        c => word.push(c),
                    }
                }
            }
            '\\' => {
                in_word = true;
                word.push(chars.next()?);
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Some(words)
}

/// One problem in the config file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{kind}", line_prefix(*.line))]
pub struct Diagnostic {
    /// The line number, counted from 1; `None` for a problem with the file.
    pub line: Option<usize>,
    /// What is wrong.
    pub kind: DiagnosticKind,
}

fn line_prefix(line: Option<usize>) -> String {
    line.map_or_else(String::new, |n| format!("line {n}: "))
}

/// What is wrong with a line or with the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiagnosticKind {
    /// The file is larger than [`MAX_FILE_BYTES`]. sat ignores all of it.
    #[error("the file is larger than {MAX_FILE_BYTES} bytes; ignored")]
    FileTooLarge,
    /// The file exists but cannot be read.
    #[error("cannot read the file: {0}")]
    Io(String),
    /// The path is not a regular file (a directory, FIFO or device).
    #[error("not a regular file; ignored")]
    NotAFile,
    /// A value starts with a double quote but does not end with one.
    #[error("the value has no closing double quote; ignored")]
    UnclosedQuote,
    /// The line is longer than [`MAX_LINE_BYTES`].
    #[error("the line is longer than {MAX_LINE_BYTES} bytes; ignored")]
    LineTooLong,
    /// The line is not valid UTF-8.
    #[error("the line is not valid UTF-8; ignored")]
    InvalidUtf8,
    /// The line has a control character (for example NUL).
    #[error("the line has a control character; ignored")]
    ControlCharacter,
    /// The line is not a comment and has no `=`.
    #[error("expected `key = value`; ignored")]
    MissingEquals,
    /// The line has a value but no key.
    #[error("the key is empty; ignored")]
    EmptyKey,
    /// sat does not know the key.
    #[error("unknown key `{0}`; ignored")]
    UnknownKey(String),
    /// The value is not valid for the key.
    #[error("bad value `{value}` for `{key}`: expected {expected}; the default applies")]
    BadValue {
        /// The key.
        key: &'static str,
        /// The value, cut to a short length.
        value: String,
        /// What the key accepts.
        expected: &'static str,
    },
    /// More than [`MAX_DIAGNOSTICS`] problems; later ones are not listed.
    #[error("too many problems; later ones are not listed")]
    TooManyProblems,
}

/// The config file path: `$XDG_CONFIG_HOME/sat/config`, else
/// `$HOME/.config/sat/config`. An empty or relative `xdg_config_home` is
/// ignored (the XDG specification says so). `None` when neither variable
/// gives an absolute directory.
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    xdg_file(xdg_config_home, home, ".config", "config")
}

/// The config file path from the environment (see [`config_path`]).
pub fn default_path() -> Option<PathBuf> {
    config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// Reads the config file from its default location ([`default_path`]).
/// Returns the path that it read (`None` when the environment gives no
/// location), the config and the diagnostics. A missing file or no
/// location gives the default [`Config`] and no diagnostics.
pub fn load() -> (Option<PathBuf>, Config, Vec<Diagnostic>) {
    let path = default_path();
    let (config, diagnostics) = match &path {
        Some(path) => load_from(path),
        None => (Config::default(), Vec::new()),
    };
    (path, config, diagnostics)
}

/// Reads and parses the config file at `path`. A missing file is not an
/// error: it gives the default [`Config`] and no diagnostics.
pub fn load_from(path: &Path) -> (Config, Vec<Diagnostic>) {
    let file_problem = |kind| (Config::default(), vec![Diagnostic { line: None, kind }]);
    match read_regular_capped(path, MAX_FILE_BYTES) {
        Ok(Some(bytes)) => parse(&bytes),
        Ok(None) => (Config::default(), Vec::new()),
        Err(ReadProblem::NotAFile) => file_problem(DiagnosticKind::NotAFile),
        Err(ReadProblem::TooLarge) => file_problem(DiagnosticKind::FileTooLarge),
        Err(ReadProblem::Open(e) | ReadProblem::Read(e)) => {
            file_problem(DiagnosticKind::Io(e.to_string()))
        }
    }
}

/// Collects diagnostics up to [`MAX_DIAGNOSTICS`].
#[derive(Default)]
struct Sink {
    list: Vec<Diagnostic>,
    overflow: bool,
}

impl Sink {
    fn push(&mut self, line: usize, kind: DiagnosticKind) {
        if self.list.len() < MAX_DIAGNOSTICS {
            self.list.push(Diagnostic {
                line: Some(line),
                kind,
            });
        } else if !self.overflow {
            self.overflow = true;
            self.list.push(Diagnostic {
                line: Some(line),
                kind: DiagnosticKind::TooManyProblems,
            });
        }
    }
}

/// Parses the contents of a config file. Never panics. Lines end with `\n`
/// or `\r\n`; a UTF-8 byte order mark at the start is skipped.
pub fn parse(bytes: &[u8]) -> (Config, Vec<Diagnostic>) {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut config = Config::default();
    let mut sink = Sink::default();
    for (index, raw) in bytes.split(|&b| b == b'\n').enumerate() {
        let number = index + 1;
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        // Blank lines and comments are free-form: no length or UTF-8 check
        // (the file cap bounds them).
        let trimmed = raw.trim_ascii();
        if trimmed.is_empty() || trimmed.first() == Some(&b'#') {
            continue;
        }
        if raw.len() > MAX_LINE_BYTES {
            sink.push(number, DiagnosticKind::LineTooLong);
            continue;
        }
        let Ok(line) = std::str::from_utf8(raw) else {
            sink.push(number, DiagnosticKind::InvalidUtf8);
            continue;
        };
        if line.chars().any(|c| c.is_control() && c != '\t') {
            sink.push(number, DiagnosticKind::ControlCharacter);
            continue;
        }
        if let Err(kind) = apply_line(&mut config, line) {
            sink.push(number, kind);
        }
    }
    (config, sink.list)
}

const FONT_SIZE_EXPECTED: &str = "a number of points from 1 to 200";
const COLOR_EXPECTED: &str = "#rrggbb or rrggbb";
const CURSOR_EXPECTED: &str = "block, bar or underline";
const SCROLLBACK_EXPECTED: &str = "a number of lines from 0 to 1000000";
const IMAGE_STORAGE_EXPECTED: &str = "a number of bytes from 0 to 4294967296";
const LINK_COMMAND_EXPECTED: &str = "a program and arguments; %s is the link, not in the program";
const PALETTE_EXPECTED: &str = "N=#rrggbb with N from 0 to 255";

/// Applies one non-comment line to `config`. On an error, `config` stays
/// as it was.
fn apply_line(config: &mut Config, line: &str) -> Result<(), DiagnosticKind> {
    let (key, value) = line.split_once('=').ok_or(DiagnosticKind::MissingEquals)?;
    let (key, value) = (key.trim(), value.trim());
    if key.is_empty() {
        return Err(DiagnosticKind::EmptyKey);
    }
    let value = unquote(value)?;
    match key {
        "font-family" => config.font_family = (!value.is_empty()).then(|| value.to_owned()),
        "font-size" => {
            config.font_size =
                parse_value("font-size", value, parse_font_size, FONT_SIZE_EXPECTED)?;
        }
        "background" => {
            config.background = parse_value("background", value, parse_color, COLOR_EXPECTED)?;
        }
        "foreground" => {
            config.foreground = parse_value("foreground", value, parse_color, COLOR_EXPECTED)?;
        }
        "cursor-style" => {
            config.cursor_style =
                parse_value("cursor-style", value, parse_cursor_style, CURSOR_EXPECTED)?;
        }
        "scrollback-lines" => {
            config.scrollback_lines = parse_value(
                "scrollback-lines",
                value,
                parse_scrollback,
                SCROLLBACK_EXPECTED,
            )?;
        }
        "image-storage-limit" => {
            config.image_storage_limit = parse_value(
                "image-storage-limit",
                value,
                parse_image_storage_limit,
                IMAGE_STORAGE_EXPECTED,
            )?;
        }
        "link-command" => {
            config.link_command = parse_value(
                "link-command",
                value,
                LinkCommand::parse,
                LINK_COMMAND_EXPECTED,
            )?;
        }
        "palette" => match parse_value("palette", value, parse_palette_entry, PALETTE_EXPECTED)? {
            Some((index, color)) => {
                config.palette.insert(index, color);
            }
            None => config.palette.clear(),
        },
        _ => return Err(DiagnosticKind::UnknownKey(cut(key))),
    }
    Ok(())
}

/// Parses `value` with `parse`; an empty value gives `None` (reset).
fn parse_value<T>(
    key: &'static str,
    value: &str,
    parse: fn(&str) -> Option<T>,
    expected: &'static str,
) -> Result<Option<T>, DiagnosticKind> {
    if value.is_empty() {
        return Ok(None);
    }
    parse(value)
        .map(Some)
        .ok_or_else(|| DiagnosticKind::BadValue {
            key,
            value: cut(value),
            expected,
        })
}

/// Cuts text to a short length for a message, at a character boundary.
fn cut(text: &str) -> String {
    const MAX_CHARS: usize = 40;
    let mut out: String = text.chars().take(MAX_CHARS).collect();
    if text.chars().nth(MAX_CHARS).is_some() {
        out.push_str("...");
    }
    out
}

/// Removes one pair of double quotes around `value`. A value that starts
/// with a quote but does not end with one (also a lone `"`) is an error.
fn unquote(value: &str) -> Result<&str, DiagnosticKind> {
    match value.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"').ok_or(DiagnosticKind::UnclosedQuote),
        None => Ok(value),
    }
}

fn parse_font_size(value: &str) -> Option<f32> {
    let size: f32 = value.parse().ok()?;
    (size.is_finite() && (FONT_SIZE_RANGE.0..=FONT_SIZE_RANGE.1).contains(&size)).then_some(size)
}

/// Parses `#rrggbb` or `rrggbb` (hex digits in either case).
fn parse_color(value: &str) -> Option<Rgb> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Rgb {
        r: channel(0)?,
        g: channel(2)?,
        b: channel(4)?,
    })
}

fn parse_cursor_style(value: &str) -> Option<CursorStyle> {
    match value {
        "block" => Some(CursorStyle::Block),
        "bar" => Some(CursorStyle::Bar),
        "underline" => Some(CursorStyle::Underline),
        _ => None,
    }
}

fn parse_scrollback(value: &str) -> Option<usize> {
    // Digits only: `usize::from_str` also takes a leading `+`.
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&n| n <= MAX_SCROLLBACK_LINES)
}

fn parse_image_storage_limit(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&n| n <= MAX_IMAGE_STORAGE_LIMIT)
}

/// Parses `N=#rrggbb`.
fn parse_palette_entry(value: &str) -> Option<(u8, Rgb)> {
    let (index, color) = value.split_once('=')?;
    let index = index.trim();
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((index.parse().ok()?, parse_color(color.trim())?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    fn rgb(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// Parses `text` and checks that it has no diagnostics.
    fn ok(text: &str) -> Config {
        let (config, diagnostics) = parse(text.as_bytes());
        assert_eq!(diagnostics, [], "unexpected diagnostics for {text:?}");
        config
    }

    /// Parses `text` and returns the config and the kinds with line numbers.
    fn bad_lines(text: &[u8]) -> (Config, Vec<(Option<usize>, DiagnosticKind)>) {
        let (config, d) = parse(text);
        (config, d.into_iter().map(|d| (d.line, d.kind)).collect())
    }

    fn is_bad_value(d: &[(Option<usize>, DiagnosticKind)], key: &str) -> bool {
        matches!(d, [(Some(1), DiagnosticKind::BadValue { key: k, .. })] if *k == key)
    }

    #[test]
    fn empty_input_is_the_default() {
        assert_eq!(ok(""), Config::default());
        assert_eq!(ok("\n\n  \n"), Config::default());
    }

    #[test]
    fn font_family() {
        assert_eq!(
            ok("font-family = Fira Code").font_family.as_deref(),
            Some("Fira Code")
        );
        assert_eq!(
            ok("font-family=\"Fira  Code\"").font_family.as_deref(),
            Some("Fira  Code")
        );
    }

    #[test]
    fn font_size() {
        assert_eq!(ok("font-size = 12.5").font_size, Some(12.5));
        assert_eq!(ok("font-size = 1").font_size, Some(1.0));
        assert_eq!(ok("font-size = 200").font_size, Some(200.0));
    }

    #[test]
    fn font_size_errors() {
        for v in [
            "0", "0.5", "200.5", "-3", "NaN", "inf", "-inf", "1e99", "big", "12pt", "1e-99",
        ] {
            let (config, d) = bad_lines(format!("font-size = {v}").as_bytes());
            assert_eq!(config.font_size, None, "{v}");
            assert!(is_bad_value(&d, "font-size"), "{v}");
        }
    }

    #[test]
    fn colors() {
        let c = ok("background = #282C34\nforeground = ffeedd");
        assert_eq!(c.background, Some(rgb(0x28, 0x2c, 0x34)));
        assert_eq!(c.foreground, Some(rgb(0xff, 0xee, 0xdd)));
    }

    #[test]
    fn color_errors() {
        for v in [
            "red", "#fff", "#12345", "#1234567", "#gg0000", "##000000", "+00000", "#ß00000",
        ] {
            let (config, d) = bad_lines(format!("background = {v}").as_bytes());
            assert_eq!(config.background, None, "{v}");
            assert!(is_bad_value(&d, "background"), "{v}");
        }
        let (config, d) = bad_lines(b"foreground = nope");
        assert_eq!(config.foreground, None);
        assert!(is_bad_value(&d, "foreground"));
    }

    #[test]
    fn cursor_style() {
        assert_eq!(
            ok("cursor-style = block").cursor_style,
            Some(CursorStyle::Block)
        );
        assert_eq!(
            ok("cursor-style = bar").cursor_style,
            Some(CursorStyle::Bar)
        );
        assert_eq!(
            ok("cursor-style = underline").cursor_style,
            Some(CursorStyle::Underline)
        );
        let (c, d) = bad_lines(b"cursor-style = Bar\ncursor-style = block_hollow");
        assert_eq!(c.cursor_style, None);
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn scrollback_lines() {
        assert_eq!(ok("scrollback-lines = 0").scrollback_lines, Some(0));
        assert_eq!(
            ok("scrollback-lines = 1000000").scrollback_lines,
            Some(1_000_000)
        );
        for v in [
            "1000001",
            "-1",
            "+5",
            "1.5",
            "99999999999999999999999",
            "ten",
        ] {
            let (c, d) = bad_lines(format!("scrollback-lines = {v}").as_bytes());
            assert_eq!(c.scrollback_lines, None, "{v}");
            assert!(is_bad_value(&d, "scrollback-lines"), "{v}");
        }
    }

    #[test]
    fn image_storage_limit() {
        assert_eq!(ok("image-storage-limit = 0").image_storage_limit, Some(0));
        assert_eq!(
            ok("image-storage-limit = 4294967296").image_storage_limit,
            Some(MAX_IMAGE_STORAGE_LIMIT)
        );
        for v in [
            "4294967297",
            "-1",
            "+5",
            "1.5",
            "99999999999999999999999",
            "big",
        ] {
            let (c, d) = bad_lines(format!("image-storage-limit = {v}").as_bytes());
            assert_eq!(c.image_storage_limit, None, "{v}");
            assert!(is_bad_value(&d, "image-storage-limit"), "{v}");
        }
    }

    #[test]
    fn palette_accumulates() {
        let c = ok("palette = 0=#000000\npalette = 255 = ffffff\npalette = 0=#010203\n");
        assert_eq!(c.palette.len(), 2);
        assert_eq!(c.palette.get(&0), Some(&rgb(1, 2, 3)));
        assert_eq!(c.palette.get(&255), Some(&rgb(255, 255, 255)));
    }

    #[test]
    fn palette_errors() {
        for v in [
            "999=#000000",
            "256=#000000",
            "-1=#000000",
            "0",
            "0=",
            "=#000000",
            "a=#000000",
            "0=red",
            "0=#000000=1",
        ] {
            let (c, d) = bad_lines(format!("palette = {v}").as_bytes());
            assert!(c.palette.is_empty(), "{v}");
            assert!(is_bad_value(&d, "palette"), "{v}");
        }
    }

    fn link(value: &str) -> Option<LinkCommand> {
        ok(&format!("link-command = {value}")).link_command
    }

    fn words(value: &str) -> Vec<String> {
        link(value).expect("a good value").words
    }

    #[test]
    fn link_command_good_values() {
        assert_eq!(
            words("firefox --private-window %s"),
            ["firefox", "--private-window", "%s"]
        );
        assert_eq!(
            words(r#""firefox --private-window %s""#),
            ["firefox", "--private-window", "%s"]
        );
        assert_eq!(words("'/opt/my browser/b' %s"), ["/opt/my browser/b", "%s"]);
        assert_eq!(words("b --url=%s"), ["b", "--url=%s"]);
        assert_eq!(words("xdg-open"), ["xdg-open"]);
        assert_eq!(words("a\tb  c"), ["a", "b", "c"]);
        assert_eq!(words(r"a\ b ''"), ["a b", ""]);
        // In double quotes only \" \\ \$ and \` are escapes.
        assert_eq!(
            words(r#"a "x \" \$ \q\\" 'y\'"#),
            ["a", r#"x " $ \q\"#, r"y\"]
        );
        // Nothing is expanded.
        assert_eq!(
            words("~/b $HOME *.x a|b;c&d>e<f#g"),
            ["~/b", "$HOME", "*.x", "a|b;c&d>e<f#g"]
        );
    }

    #[test]
    fn link_command_bad_values() {
        for v in [
            "firefox 'abc",
            "'firefox %s",
            r"firefox %s\",
            r"firefox \",
            r#"b "a\"#,
            "%s",
            "%s firefox",
            "fire%sfox x",
            "'%s' x",
            "'' x",
            "b %s %s %s %s %s %s %s %s %s",
            "b %s%s%s%s%s%s%s%s%s",
        ] {
            let (c, d) = bad_lines(format!("link-command = {v}").as_bytes());
            assert_eq!(c.link_command, None, "{v}");
            assert!(is_bad_value(&d, "link-command"), "{v}");
        }
        // The config syntax: a value that starts with a quote must end with one.
        let (c, d) = bad_lines(br#"link-command = "/opt/my browser/b" %s"#);
        assert_eq!(c.link_command, None);
        assert_eq!(d, [(Some(1), DiagnosticKind::UnclosedQuote)]);
        // Eight placeholders are fine.
        assert!(link("b %s %s %s %s %s %s %s %s").is_some());
    }

    #[test]
    fn link_command_empty_resets() {
        let c = ok("link-command = b %s\nlink-command =");
        assert_eq!(c.link_command, None);
    }

    #[test]
    fn link_command_args() {
        let c = link("firefox --private-window %s").expect("valid");
        assert_eq!(c.program(), "firefox");
        for t in [
            "https://a.example/x?a=1&b=2",
            "has space 'q' \"d\"",
            "$(rm -rf ~); `id` | x > y",
            "-n --gpu-launcher=evil",
            "%s %s",
            "",
        ] {
            assert_eq!(c.args(t), ["firefox", "--private-window", t], "{t}");
        }
        let c = link("b --url=%s --also=x%sy").expect("valid");
        assert_eq!(c.args("u v"), ["b", "--url=u v", "--also=xu vy"]);
        // No %s: the target is the last argument.
        let c = link("b -x").expect("valid");
        assert_eq!(c.args("-t; x"), ["b", "-x", "-t; x"]);
        // A % that is not followed by s stays.
        let c = link("b 100%% 50%").expect("valid");
        assert_eq!(c.args("t"), ["b", "100%%", "50%", "t"]);
        // Many placeholders in one word; the target is not expanded again.
        let c = link("b %s%s%s%s%s%s%s%s").expect("valid");
        assert_eq!(c.args("%s"), ["b", "%s%s%s%s%s%s%s%s"]);
    }

    #[test]
    fn expected_texts_state_the_limits() {
        assert!(LINK_COMMAND_EXPECTED.contains("%s"));
        let (lo, hi) = FONT_SIZE_RANGE;
        assert_eq!(
            FONT_SIZE_EXPECTED,
            format!("a number of points from {lo} to {hi}")
        );
        assert_eq!(
            SCROLLBACK_EXPECTED,
            format!("a number of lines from 0 to {MAX_SCROLLBACK_LINES}")
        );
    }

    #[test]
    fn empty_value_resets() {
        let c = ok(
            "font-size = 12\nfont-size =\nfont-family = X\nfont-family = \"\"\n\
                    palette = 1=#000000\npalette =\ncursor-style = bar\ncursor-style =",
        );
        assert_eq!(c, Config::default());
    }

    #[test]
    fn last_value_wins() {
        let c = ok("font-size = 10\nfont-size = 14\nbackground = #000000\nbackground = #111111");
        assert_eq!(c.font_size, Some(14.0));
        assert_eq!(c.background, Some(rgb(0x11, 0x11, 0x11)));
    }

    #[test]
    fn a_bad_line_keeps_the_earlier_value() {
        let (c, d) = bad_lines(b"font-size = 10\nfont-size = nope");
        assert_eq!(c.font_size, Some(10.0));
        assert_eq!(d.len(), 1);
        assert_eq!(d.first().map(|d| d.0), Some(Some(2)));
    }

    #[test]
    fn comments_blank_lines_and_whitespace() {
        let c = ok("# comment\n\n   # indented comment\n\t font-size\t=\t 9 \n#font-size = 20\n");
        assert_eq!(c.font_size, Some(9.0));
    }

    #[test]
    fn comments_may_hold_any_bytes() {
        let (c, d) = bad_lines(b"# \xff\xfe\x00 garbage\nfont-size = 9");
        assert_eq!(d, []);
        assert_eq!(c.font_size, Some(9.0));
    }

    #[test]
    fn a_comment_does_not_follow_a_value() {
        // As in Ghostty: no trailing comments.
        let (c, d) = bad_lines(b"font-size = 9 # small");
        assert_eq!(c.font_size, None);
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn quotes() {
        assert_eq!(
            ok("background = \"#000000\"").background,
            Some(rgb(0, 0, 0))
        );
        assert_eq!(
            ok("font-family = \" Spaced \"").font_family.as_deref(),
            Some(" Spaced ")
        );
        let (c, d) = bad_lines(b"background = \"#000000");
        assert_eq!(c.background, None);
        assert_eq!(d.len(), 1);
        // A lone quote is not a pair.
        let (c, d) = bad_lines(b"background = \"");
        assert_eq!(c.background, None);
        assert_eq!(d.len(), 1);
        // font-family too: an unclosed quote is an error, not a family name.
        let (c, d) = bad_lines(b"font-family = \"abc");
        assert_eq!(c.font_family, None);
        assert_eq!(d, [(Some(1), DiagnosticKind::UnclosedQuote)]);
    }

    #[test]
    fn long_comment_and_blank_lines_are_not_errors() {
        let mut text = b"# ".to_vec();
        text.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES * 2));
        text.extend(b"\n");
        text.extend(std::iter::repeat_n(b' ', MAX_LINE_BYTES * 2));
        text.extend(b"\nfont-size = 12\n");
        let (c, d) = parse(&text);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(c.font_size, Some(12.0));
    }

    #[test]
    fn crlf_line_ends() {
        let c = ok("font-size = 11\r\nbackground = #000000\r\n# c\r\n\r\nfont-family = Mono\r\n");
        assert_eq!(c.font_size, Some(11.0));
        assert_eq!(c.background, Some(rgb(0, 0, 0)));
        assert_eq!(c.font_family.as_deref(), Some("Mono"));
    }

    #[test]
    fn byte_order_mark_is_skipped() {
        let (c, d) = parse(b"\xef\xbb\xbffont-size = 11");
        assert_eq!(d, []);
        assert_eq!(c.font_size, Some(11.0));
    }

    #[test]
    fn unknown_key() {
        let (c, d) = bad_lines(b"font-size = 10\nfoo = bar\nFont-Size = 3");
        assert_eq!(c.font_size, Some(10.0));
        assert_eq!(
            d,
            [
                (Some(2), DiagnosticKind::UnknownKey("foo".into())),
                (Some(3), DiagnosticKind::UnknownKey("Font-Size".into())),
            ]
        );
    }

    #[test]
    fn bad_lines_have_their_own_kinds() {
        let (_, d) = bad_lines(b"just text\n= value\n=\n");
        assert_eq!(
            d,
            [
                (Some(1), DiagnosticKind::MissingEquals),
                (Some(2), DiagnosticKind::EmptyKey),
                (Some(3), DiagnosticKind::EmptyKey),
            ]
        );
    }

    #[test]
    fn invalid_utf8_and_control_characters() {
        let (c, d) = bad_lines(
            b"font-family = \xff\xfe\nfont-family = a\x00b\nfont-family = a\rb\nfont-size = 9",
        );
        assert_eq!(c.font_family, None);
        assert_eq!(c.font_size, Some(9.0));
        assert_eq!(
            d,
            [
                (Some(1), DiagnosticKind::InvalidUtf8),
                (Some(2), DiagnosticKind::ControlCharacter),
                (Some(3), DiagnosticKind::ControlCharacter),
            ]
        );
    }

    #[test]
    fn long_line_is_ignored_and_the_next_line_works() {
        let mut text = b"font-family = ".to_vec();
        text.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES));
        text.extend_from_slice(b"\nfont-size = 9");
        let (c, d) = bad_lines(&text);
        assert_eq!(d, [(Some(1), DiagnosticKind::LineTooLong)]);
        assert_eq!(c.font_family, None);
        assert_eq!(c.font_size, Some(9.0));
    }

    #[test]
    fn line_at_the_cap_is_read() {
        let mut line = b"font-family = ".to_vec();
        let prefix = line.len();
        line.resize(MAX_LINE_BYTES, b'x');
        let (c, d) = bad_lines(&line);
        assert_eq!(d, []);
        assert_eq!(
            c.font_family.map(|f| f.len()),
            Some(MAX_LINE_BYTES - prefix)
        );
    }

    #[test]
    fn diagnostics_are_capped() {
        let text = "nope\n".repeat(MAX_DIAGNOSTICS * 3);
        let (_, d) = parse(text.as_bytes());
        assert_eq!(d.len(), MAX_DIAGNOSTICS + 1);
        assert_eq!(
            d.last().map(|d| &d.kind),
            Some(&DiagnosticKind::TooManyProblems)
        );
    }

    #[test]
    fn diagnostic_message_has_the_line_number() {
        let (_, d) = parse(b"\nnope");
        assert_eq!(
            d.first().map(ToString::to_string).as_deref(),
            Some("line 2: expected `key = value`; ignored")
        );
    }

    #[test]
    fn long_values_are_cut_in_messages() {
        let (_, d) = parse(format!("background = {}", "z".repeat(500)).as_bytes());
        let msg = d.first().map(ToString::to_string).unwrap_or_default();
        assert!(msg.len() < 200, "{msg}");
    }

    #[test]
    fn path_from_environment() {
        let p =
            |x: Option<&str>, h: Option<&str>| config_path(x.map(Into::into), h.map(Into::into));
        assert_eq!(p(Some("/x"), Some("/h")), Some("/x/sat/config".into()));
        assert_eq!(p(None, Some("/h")), Some("/h/.config/sat/config".into()));
        assert_eq!(
            p(Some(""), Some("/h")),
            Some("/h/.config/sat/config".into())
        );
        assert_eq!(
            p(Some("rel"), Some("/h")),
            Some("/h/.config/sat/config".into())
        );
        assert_eq!(p(None, None), None);
        assert_eq!(p(None, Some("rel")), None);
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let (c, d) = load_from(Path::new("/nonexistent-dir-for-sat-tests/config"));
        assert_eq!((c, d), (Config::default(), Vec::new()));
    }

    #[test]
    fn file_is_read_and_a_directory_is_reported() {
        let scratch = Scratch::new("config");
        let dir = scratch.path();
        let file = dir.join("config");
        std::fs::write(&file, "font-size = 13\nbad").expect("write the file");
        let (c, d) = load_from(&file);
        assert_eq!(c.font_size, Some(13.0));
        assert_eq!(d.len(), 1);
        // A directory in place of the file (the same for a FIFO or a
        // device): not read, one diagnostic, no panic.
        let (c, d) = load_from(dir);
        assert_eq!(c, Config::default());
        assert!(matches!(
            d.as_slice(),
            [Diagnostic {
                line: None,
                kind: DiagnosticKind::NotAFile
            }]
        ));
    }

    #[test]
    fn file_over_the_cap_is_ignored() {
        let dir = Scratch::new("big");
        let file = dir.path().join("config");
        let mut text = b"font-size = 13\n".to_vec();
        text.resize(MAX_FILE_BYTES + 1, b'\n');
        std::fs::write(&file, text).expect("write the file");
        let (c, d) = load_from(&file);
        assert_eq!(c, Config::default());
        assert_eq!(
            d,
            [Diagnostic {
                line: None,
                kind: DiagnosticKind::FileTooLarge
            }]
        );
    }
}
