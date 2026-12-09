//! The scrubber of `sat-record --scrub`: copies a recording and replaces
//! the content text with filler, so that a recording of a real session can
//! become a fixture. The output always has exactly the input's byte length
//! (the `.timing` byte counts remain valid) and, where possible, the
//! display width.
//!
//! The scrubber is allow-list based (default-deny): only the items listed
//! here stay; everything else becomes filler. Sequence syntax: ECMA-48 and
//! <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>; kitty
//! graphics: <https://sw.kovidgoyal.net/kitty/graphics-protocol/>; kitty
//! notifications: <https://sw.kovidgoyal.net/kitty/desktop-notifications/>;
//! OSC 133: <https://sw.kovidgoyal.net/kitty/shell-integration/#notes-for-shell-developers>.
//!
//! What stays:
//!
//! - C0 controls, ESC sequences (intermediates and final byte), CSI
//!   (parameters, intermediates, final byte).
//! - DCS: the parameter, intermediate and final bytes; the data is filler.
//! - APC `G` (kitty graphics): the control keys (letters, digits, `=`, `,`,
//!   `-`) up to the first `;`; the payload is filler. Other APC, SOS and PM:
//!   all filler.
//! - OSC: only when the number is 1 to 4 ASCII digits; otherwise the whole
//!   payload is filler. A payload that is only the number stays.
//!   - 4, 5, 6, 10 to 19, 104 to 119 (colours): digits, `?`, `rgb:`/`rgba:`/
//!     `rgbi:` specs and `#hex`; other tokens are filler.
//!   - 133 (prompt marks): the mark letter, a numeric exit code after `D`,
//!     and the keys of options with `=`; option values are filler.
//!   - 9;4 (progress): only as `4;<digits>` or `4;<digits>;<digits>`;
//!     other OSC 9 text is filler.
//!   - 8 (hyperlinks): the parameter keys with `=` (values are filler), the
//!     `;`, and in the URI `:` and `/`; without `;` all filler.
//!   - 7 (working directory): `;`, `:` and `/` stay.
//!   - 777: `notify;` and the `;` between the texts.
//!   - 99 (kitty notifications): the metadata keys `d`, `e`, `w` (digits),
//!     `p`, `a`, `o`, `u` (known letters) with values; other single-letter
//!     keys with `=` and a filler value; the payload is filler; without `;`
//!     all filler.
//!   - 7501 (sat program status): the values of `state`, `kind` and
//!     `progress` when they are in the known sets; `app` when it matches
//!     `[a-z0-9._-]{1,32}`; `id` with its `/`; `msg` and `title` become the
//!     base64 of filler (canonical base64 only, else `x`). Other fields are
//!     filler. The payload `?` stays.
//!   - All other OSCs (0, 1, 2 titles, 52, 1337, ...): payload filler, `;`
//!     stays.
//! - Printed text: each UTF-8 character becomes a filler of the same byte
//!   length (`x`; two bytes `é`, three `•`, both width 1; four `😀`, width
//!   2). An invalid byte becomes `x`.
//!
//! Limits: the scrubber removes the text that programs show in normal use
//! (screen text, titles, notifications, messages, paths, URIs). It keeps
//! the structure of sequences, so a program that deliberately encodes data
//! in kept parts (ESC and CSI final and parameter bytes, APC `G` key
//! values, OSC 99 option values, OSC 8 and OSC 133 key names, OSC 7501
//! `app` and `id`, digit runs, colour specs) gets it through. Check every
//! scrubbed fixture by hand before it goes into the repository
//! (docs/testing.md, "Fixture recorder").

/// The filler for a character of `len` bytes.
fn filler_char(len: usize) -> &'static str {
    match len {
        2 => "é",
        3 => "•",
        4 => "😀",
        _ => "x",
    }
}

/// The length of the valid UTF-8 character at the start of `bytes`.
fn char_len(bytes: &[u8]) -> Option<usize> {
    let first = *bytes.first()?;
    let len = match first {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    std::str::from_utf8(bytes.get(..len)?).ok().map(|_| len)
}

/// Replaces the text in `bytes` with filler. Bytes below 0x20, DEL and the
/// bytes in `keep` stay.
fn filler(bytes: &[u8], keep: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b < 0x20 || b == 0x7f || keep.contains(&b) {
            out.push(b);
            i += 1;
        } else if let Some(n) = bytes.get(i..).and_then(char_len) {
            out.extend_from_slice(filler_char(n).as_bytes());
            i += n;
        } else {
            out.push(b'x');
            i += 1;
        }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The decoded length of canonical base64 text (padding optional, but
/// correct when present), or `None` for anything else.
fn b64_decoded_len(text: &[u8]) -> Option<usize> {
    let pad = text.iter().rev().take_while(|&&b| b == b'=').count();
    if pad > 2 {
        return None;
    }
    let body = text.get(..text.len() - pad)?;
    if !body.iter().all(|b| B64.contains(b)) {
        return None;
    }
    let rem = body.len() % 4;
    if pad > 0 && rem != 4 - pad {
        return None;
    }
    match rem {
        1 => None,
        0 => Some(body.len() / 4 * 3),
        r => Some(body.len() / 4 * 3 + r - 1),
    }
}

/// Base64 (with padding when `pad`) of `n` times `x`.
fn b64_of_x(n: usize, pad: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut left = n;
    // Every `x` group "xxx" encodes to "eHh4".
    while left >= 3 {
        out.extend_from_slice(b"eHh4");
        left -= 3;
    }
    match left {
        // "x" is "eA==", "xx" is "eHg=".
        1 => out.extend_from_slice(if pad { b"eA==" } else { b"eA" }),
        2 => out.extend_from_slice(if pad { b"eHg=" } else { b"eHg" }),
        _ => {}
    }
    out
}

/// Writes `value` as base64 of filler with exactly `value.len()` bytes;
/// `x` repeated when `value` is not canonical base64.
fn scrub_b64(value: &[u8], out: &mut Vec<u8>) {
    if let Some(n) = b64_decoded_len(value) {
        let enc = b64_of_x(n, value.ends_with(b"="));
        if enc.len() == value.len() {
            out.extend(enc);
            return;
        }
    }
    out.extend(std::iter::repeat_n(b'x', value.len()));
}

fn is_digits(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

/// Writes `value` when `ok`, else filler.
fn keep_if(ok: bool, value: &[u8], out: &mut Vec<u8>) {
    if ok {
        out.extend_from_slice(value);
    } else {
        filler(value, b"", out);
    }
}

/// OSC numbers whose payload is colour data.
fn osc_is_colour(number: &[u8]) -> bool {
    let n = std::str::from_utf8(number)
        .ok()
        .and_then(|n| n.parse::<u16>().ok());
    matches!(n, Some(4..=6 | 10..=19 | 104..=119))
}

/// Splits `bytes` at the first `sep`, without the separator.
fn split_at_byte(bytes: &[u8], sep: u8) -> Option<(&[u8], &[u8])> {
    let p = bytes.iter().position(|&b| b == sep)?;
    Some((bytes.get(..p)?, bytes.get(p + 1..)?))
}

/// Writes the value of a known key; returns `false` for an unknown key.
type ValueRule = fn(&[u8], &[u8], &mut Vec<u8>) -> bool;

/// Scrubs `key=value` fields separated by `sep`. `value_rule` writes the
/// value of a known key and returns `false` for an unknown key; the whole
/// field (key too) then becomes filler, as does a field without `=`.
fn scrub_fields(fields: &[u8], sep: u8, out: &mut Vec<u8>, value_rule: ValueRule) {
    for (i, field) in fields.split(|&b| b == sep).enumerate() {
        if i > 0 {
            out.push(sep);
        }
        let start = out.len();
        if let Some((key, value)) = split_at_byte(field, b'=') {
            out.extend_from_slice(key);
            out.push(b'=');
            if value_rule(key, value, out) {
                continue;
            }
            out.truncate(start);
        }
        filler(field, b"", out);
    }
}

fn app_ok(value: &[u8]) -> bool {
    (1..=32).contains(&value.len())
        && value
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

fn rule_7501(key: &[u8], value: &[u8], out: &mut Vec<u8>) -> bool {
    match key {
        b"state" => keep_if(
            matches!(
                value,
                b"idle" | b"working" | b"done" | b"blocked" | b"error" | b"clear" | b"?"
            ),
            value,
            out,
        ),
        b"kind" => keep_if(
            matches!(value, b"permission" | b"question" | b"auth"),
            value,
            out,
        ),
        b"progress" => keep_if(is_digits(value), value, out),
        b"app" => keep_if(app_ok(value), value, out),
        b"id" => filler(value, b"/", out),
        b"msg" | b"title" => scrub_b64(value, out),
        _ => return false,
    }
    true
}

fn rule_99(key: &[u8], value: &[u8], out: &mut Vec<u8>) -> bool {
    match key {
        b"d" | b"e" | b"w" => keep_if(is_digits(value) && value.len() <= 4, value, out),
        b"p" => keep_if(
            matches!(
                value,
                b"title" | b"body" | b"close" | b"icon" | b"alive" | b"?"
            ),
            value,
            out,
        ),
        b"a" | b"o" | b"u" => keep_if(
            value.len() <= 32
                && value
                    .iter()
                    .all(|b| matches!(b, b'a'..=b'z' | b',' | b'-' | b'?')),
            value,
            out,
        ),
        // Other single-letter keys (id, name, icon, ...): the value is data.
        k if k.len() == 1 && k.iter().all(u8::is_ascii_alphabetic) => filler(value, b"", out),
        _ => return false,
    }
    true
}

/// A key of an option list: word characters only.
fn word_key(key: &[u8]) -> bool {
    !key.is_empty()
        && key.len() <= 16
        && key.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// OSC 8 parameters and OSC 133 options: the key stays, the value is filler.
fn rule_key_only(key: &[u8], value: &[u8], out: &mut Vec<u8>) -> bool {
    if !word_key(key) {
        return false;
    }
    filler(value, b"", out);
    true
}

fn scrub_7501(fields: &[u8], out: &mut Vec<u8>) {
    if fields == b"?" {
        out.push(b'?');
        return;
    }
    scrub_fields(fields, b':', out, rule_7501);
}

/// OSC 133: `<mark letter>[;<exit code after D>][;key=value]...`.
fn scrub_133(rest: &[u8], out: &mut Vec<u8>) {
    let mut tokens = rest.split(|&b| b == b';');
    let mark = tokens.next().unwrap_or_default();
    let is_mark = mark.len() == 1 && mark.iter().all(u8::is_ascii_uppercase);
    keep_if(is_mark, mark, out);
    for (i, token) in tokens.enumerate() {
        out.push(b';');
        if is_mark && i == 0 && mark == b"D" && is_digits(token) && token.len() <= 3 {
            out.extend_from_slice(token);
        } else {
            scrub_fields(token, 0, out, rule_key_only);
        }
    }
}

/// Colour OSC payload: tokens separated by `;`.
fn scrub_colour(rest: &[u8], out: &mut Vec<u8>) {
    for (i, token) in rest.split(|&b| b == b';').enumerate() {
        if i > 0 {
            out.push(b';');
        }
        let spec = ["rgb:", "rgba:", "rgbi:"]
            .iter()
            .find_map(|p| token.strip_prefix(p.as_bytes()))
            .is_some_and(|s| {
                s.iter()
                    .all(|b| b.is_ascii_hexdigit() || *b == b'/' || *b == b'.')
            });
        let hex = token
            .strip_prefix(b"#")
            .is_some_and(|s| !s.is_empty() && s.iter().all(u8::is_ascii_hexdigit));
        keep_if(token == b"?" || is_digits(token) || spec || hex, token, out);
    }
}

/// OSC 9 payload is progress (`4;<digits>[;<digits>]`).
fn is_progress(rest: &[u8]) -> bool {
    let Some(p) = rest.strip_prefix(b"4;") else {
        return false;
    };
    let mut parts = p.split(|&b| b == b';');
    let first = parts.next().unwrap_or_default();
    let second = parts.next();
    parts.next().is_none() && is_digits(first) && second.is_none_or(is_digits)
}

/// Scrubs the payload of one OSC (the bytes between `ESC ]` and the
/// terminator).
fn scrub_osc(payload: &[u8], out: &mut Vec<u8>) {
    let (number, rest) = match split_at_byte(payload, b';') {
        Some((number, rest)) => (number, Some(rest)),
        None => (payload, None),
    };
    if !is_digits(number) || number.len() > 4 {
        filler(payload, b"", out);
        return;
    }
    out.extend_from_slice(number);
    let Some(rest) = rest else { return };
    out.push(b';');
    match number {
        b"7501" => scrub_7501(rest, out),
        b"133" => scrub_133(rest, out),
        b"9" => keep_if(is_progress(rest), rest, out),
        b"8" => match split_at_byte(rest, b';') {
            Some((params, uri)) => {
                scrub_fields(params, b':', out, rule_key_only);
                out.push(b';');
                filler(uri, b":/", out);
            }
            None => filler(rest, b"", out),
        },
        b"777" => match rest.strip_prefix(b"notify;") {
            Some(text) => {
                out.extend_from_slice(b"notify;");
                filler(text, b";", out);
            }
            None => filler(rest, b";", out),
        },
        b"7" => filler(rest, b";:/", out),
        b"99" => match split_at_byte(rest, b';') {
            Some((metadata, text)) => {
                scrub_fields(metadata, b':', out, rule_99);
                out.push(b';');
                filler(text, b"", out);
            }
            None => filler(rest, b"", out),
        },
        n if osc_is_colour(n) => scrub_colour(rest, out),
        _ => filler(rest, b";", out),
    }
}

/// Scrubs a whole recording.
pub(crate) fn scrub(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while let Some(&b) = input.get(i) {
        if b == 0x1b {
            i = escape(input, i, &mut out);
        } else if b < 0x20 || b == 0x7f {
            out.push(b);
            i += 1;
        } else if let Some(n) = input.get(i..).and_then(char_len) {
            out.extend_from_slice(filler_char(n).as_bytes());
            i += n;
        } else {
            out.push(b'x');
            i += 1;
        }
    }
    out
}

/// The end of a string sequence body that starts at `start`: the index of
/// the ESC that ends it (or of the end of input).
fn string_end(input: &[u8], start: usize) -> usize {
    input
        .get(start..)
        .and_then(|s| s.iter().position(|&b| b == 0x1b))
        .map_or(input.len(), |p| start + p)
}

/// Writes the ST that ends a string sequence at `end`; returns the index
/// after it. A lone ESC is left for the main loop.
fn string_terminator(input: &[u8], end: usize, out: &mut Vec<u8>) -> usize {
    if input.get(end) == Some(&0x1b) && input.get(end + 1) == Some(&b'\\') {
        out.extend_from_slice(b"\x1b\\");
        end + 2
    } else {
        end
    }
}

/// Handles the string sequence DCS, SOS, PM or APC (introducer `kind`).
fn string_sequence(input: &[u8], kind: u8, start: usize, out: &mut Vec<u8>) -> usize {
    out.push(kind);
    let end = string_end(input, start);
    let body = input.get(start..end).unwrap_or_default();
    match kind {
        b'P' => {
            // Parameters and intermediates, a final byte, then the data.
            let head = body.iter().take_while(|b| matches!(b, 0x20..=0x3f)).count();
            let fin = usize::from(body.get(head).is_some_and(|b| matches!(b, 0x40..=0x7e)));
            out.extend_from_slice(body.get(..head + fin).unwrap_or_default());
            filler(body.get(head + fin..).unwrap_or_default(), b"", out);
        }
        b'_' if body.first() == Some(&b'G') => {
            out.push(b'G');
            let rest = body.get(1..).unwrap_or_default();
            let (keys, payload) =
                split_at_byte(rest, b';').map_or((rest, None), |(k, p)| (k, Some(p)));
            for &b in keys {
                if b.is_ascii_alphanumeric() || matches!(b, b'=' | b',' | b'-') {
                    out.push(b);
                } else {
                    filler(&[b], b"", out);
                }
            }
            if let Some(payload) = payload {
                out.push(b';');
                filler(payload, b"", out);
            }
        }
        _ => filler(body, b"", out),
    }
    string_terminator(input, end, out)
}

/// Handles the sequence that starts with the ESC at `start`; returns the
/// index after it.
fn escape(input: &[u8], start: usize, out: &mut Vec<u8>) -> usize {
    out.push(0x1b);
    let mut i = start + 1;
    let Some(&kind) = input.get(i) else { return i };
    match kind {
        b'[' => {
            out.push(kind);
            i += 1;
            // Parameters and intermediates, then a final byte.
            while let Some(&b) = input.get(i) {
                match b {
                    0x1b => return i,
                    0x40..=0x7e => {
                        out.push(b);
                        return i + 1;
                    }
                    0..=0x3f => {
                        out.push(b);
                        i += 1;
                    }
                    _ => return i,
                }
            }
            i
        }
        b']' => {
            i += 1;
            let begin = i;
            while let Some(&b) = input.get(i) {
                if b == 0x07 || b == 0x1b {
                    break;
                }
                i += 1;
            }
            out.push(kind);
            scrub_osc(input.get(begin..i).unwrap_or_default(), out);
            match input.get(i) {
                Some(0x07) => {
                    out.push(0x07);
                    i + 1
                }
                // ESC: ST (ESC \) ends the OSC; anything else starts a new
                // sequence, which the main loop handles.
                _ => string_terminator(input, i, out),
            }
        }
        b'P' | b'X' | b'^' | b'_' => string_sequence(input, kind, i + 1, out),
        0x20..=0x2f => {
            // Intermediates, then a final byte.
            while let Some(&b) = input.get(i) {
                match b {
                    0x20..=0x2f => {
                        out.push(b);
                        i += 1;
                    }
                    0x30..=0x7e => {
                        out.push(b);
                        return i + 1;
                    }
                    _ => return i,
                }
            }
            i
        }
        0x30..=0x7e => {
            out.push(kind);
            i + 1
        }
        _ => i,
    }
}

/// Replaces each absolute path in `text` (a `.steps` or `.meta` file) with
/// `<path>`: a `/` at the start of a word, followed by non-blank text.
pub(crate) fn scrub_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let word_start = prev.is_none_or(|p| !(p.is_alphanumeric() || "._-/~".contains(p)));
        if c == '/' && word_start && chars.peek().is_some_and(|n| !n.is_whitespace()) {
            while chars
                .peek()
                .is_some_and(|n| !n.is_whitespace() && !"'\"".contains(*n))
            {
                chars.next();
            }
            out.push_str("<path>");
            prev = Some('>');
        } else {
            out.push(c);
            prev = Some(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(input: &[u8]) -> Vec<u8> {
        let out = scrub(input);
        assert_eq!(out.len(), input.len(), "{input:?} -> {out:?}");
        out
    }

    fn st(input: &[u8]) -> String {
        String::from_utf8(s(input)).expect("the scrubber output is UTF-8 here")
    }

    #[test]
    fn text_keeps_length_and_width() {
        assert_eq!(s(b"Hello, world"), b"xxxxxxxxxxxx");
        assert_eq!(s("é".as_bytes()), "é".as_bytes());
        assert_eq!(
            s("ab\u{e9}\u{4e2d}\u{1f680}".as_bytes()),
            "xxé•😀".as_bytes()
        );
        assert_eq!(s(b"a\xffb\xc3"), b"xxxx");
        assert_eq!(s(b"\xe2\x82"), b"xx");
        assert_eq!(s(b"\x80\xf8\xc0\xaf"), b"xxxx");
    }

    #[test]
    fn controls_and_escape_sequences_stay() {
        let seq: &[u8] =
            b"\r\n\t\x08\x07\x1b[1;31m\x1b[?1004h\x1b[>1u\x1b[38:2::1:2:3m\x1b(B\x1b7\x1b=\x1b[c";
        assert_eq!(s(seq), seq);
        assert_eq!(s(b"ab\x1b[1mcd\x1b[0m"), b"xx\x1b[1mxx\x1b[0m");
        // Colour, prompt-mark and progress OSCs stay.
        let osc: &[u8] = b"\x1b]10;?\x07\x1b]11;rgb:0000/0000/0000\x1b\\\x1b]133;A\x07\x1b]9;4;1;50\x07\x1b]104\x07";
        assert_eq!(s(osc), osc);
    }

    #[test]
    fn string_sequences() {
        // DCS: structure stays, data is filler.
        assert_eq!(
            st(b"\x1bP1;2$qsecret text\x1b\\"),
            "\x1bP1;2$qxxxxxxxxxxx\x1b\\"
        );
        assert_eq!(st(b"\x1bP+q544e\x1b\\"), "\x1bP+qxxxx\x1b\\");
        assert_eq!(st(b"\x1bPabc\x1b\\"), "\x1bPaxx\x1b\\");
        // APC G: control keys stay, payload is filler.
        assert_eq!(
            st(b"\x1b_Ga=T,f=100,i=7;QUJDREVG\x1b\\"),
            "\x1b_Ga=T,f=100,i=7;xxxxxxxx\x1b\\"
        );
        assert_eq!(st(b"\x1b_Ga=q,t=f/tmp\x1b\\"), "\x1b_Ga=q,t=fxtmp\x1b\\");
        // Other APC, SOS, PM: all filler.
        assert_eq!(st(b"\x1b_Hello;there\x1b\\"), "\x1b_xxxxxxxxxxx\x1b\\");
        assert_eq!(st(b"\x1bXsecret\x1b\\"), "\x1bXxxxxxx\x1b\\");
        assert_eq!(st(b"\x1b^secret\x1b\\"), "\x1b^xxxxxx\x1b\\");
        // No terminator.
        assert_eq!(st(b"\x1b_Gi=1;abc"), "\x1b_Gi=1;xxx");
        assert_eq!(st(b"\x1bXabc"), "\x1bXxxx");
    }

    #[test]
    fn titles_and_notifications() {
        assert_eq!(s(b"\x1b]0;My secret\x07"), b"\x1b]0;xxxxxxxxx\x07");
        assert_eq!(s(b"\x1b]2;a b\x1b\\"), b"\x1b]2;xxx\x1b\\");
        assert_eq!(
            s(b"\x1b]1;\xe2\x9c\xb3 hi\x07"),
            "\x1b]1;•xxx\x07".as_bytes()
        );
        assert_eq!(s(b"\x1b]9;Build done\x07"), b"\x1b]9;xxxxxxxxxx\x07");
        assert_eq!(
            s(b"\x1b]777;notify;Title;Body text\x07"),
            b"\x1b]777;notify;xxxxx;xxxxxxxxx\x07"
        );
        assert_eq!(
            s(b"\x1b]99;i=1:d=0;Hello\x07"),
            b"\x1b]99;i=x:d=0;xxxxx\x07"
        );
        assert_eq!(s(b"\x1b]52;c;c2VjcmV0\x07"), b"\x1b]52;x;xxxxxxxx\x07");
    }

    #[test]
    fn osc_number_not_digits_is_all_filler() {
        assert_eq!(st(b"\x1b]secret;text\x07"), "\x1b]xxxxxxxxxxx\x07");
        assert_eq!(st(b"\x1b]no semicolon\x07"), "\x1b]xxxxxxxxxxxx\x07");
        assert_eq!(st(b"\x1b]7a;x\x07"), "\x1b]xxxx\x07");
        assert_eq!(st(b"\x1b]12345;x\x07"), "\x1b]xxxxxxx\x07");
        assert_eq!(st(b"\x1b];x\x07"), "\x1b]xx\x07");
        assert_eq!(
            st(b"\x1b]7501x;state=idle\x07"),
            "\x1b]xxxxxxxxxxxxxxxx\x07"
        );
    }

    #[test]
    fn colours_keep_only_colour_data() {
        assert_eq!(
            st(b"\x1b]4;1;rgb:ff/00/00\x07"),
            "\x1b]4;1;rgb:ff/00/00\x07"
        );
        assert_eq!(st(b"\x1b]4;1;#ff0000\x07"), "\x1b]4;1;#ff0000\x07");
        assert_eq!(st(b"\x1b]11;secret\x07"), "\x1b]11;xxxxxx\x07");
        assert_eq!(
            st(b"\x1b]10;rgb:zz/secret\x07"),
            "\x1b]10;xxxxxxxxxxxxx\x07"
        );
        assert_eq!(st(b"\x1b]22;text-cursor\x07"), "\x1b]22;xxxxxxxxxxx\x07");
    }

    #[test]
    fn osc_99_and_8() {
        assert_eq!(st(b"\x1b]99;secret\x07"), "\x1b]99;xxxxxx\x07");
        assert_eq!(
            st(b"\x1b]99;i=abc:d=0:p=body:zz=q;Hi there\x07"),
            "\x1b]99;i=xxx:d=0:p=body:xxxx;xxxxxxxx\x07"
        );
        assert_eq!(st(b"\x1b]8;secret\x07"), "\x1b]8;xxxxxx\x07");
        assert_eq!(
            st(b"\x1b]8;id=a1b2;https://example.org/p\x07link\x1b]8;;\x07"),
            "\x1b]8;id=xxxx;xxxxx://xxxxxxxxxxx/x\x07xxxx\x1b]8;;\x07"
        );
        assert_eq!(st(b"\x1b]8;bad key=v;u\x07"), "\x1b]8;xxxxxxxxx;x\x07");
    }

    #[test]
    fn uris() {
        assert_eq!(
            s(b"\x1b]7;file://host/home/me\x07"),
            b"\x1b]7;xxxx://xxxx/xxxx/xx\x07"
        );
    }

    #[test]
    fn osc_133_marks() {
        assert_eq!(st(b"\x1b]133;A\x07"), "\x1b]133;A\x07");
        assert_eq!(st(b"\x1b]133;D;0\x07"), "\x1b]133;D;0\x07");
        assert_eq!(
            st(b"\x1b]133;D;127;aid=77\x07"),
            "\x1b]133;D;127;aid=xx\x07"
        );
        assert_eq!(
            st(b"\x1b]133;A;cl=m;aid=secret\x07"),
            "\x1b]133;A;cl=x;aid=xxxxxx\x07"
        );
        assert_eq!(
            st(b"\x1b]133;C;cmdline_url=ls%20-l\x07"),
            "\x1b]133;C;cmdline_url=xxxxxxx\x07"
        );
        // Not a mark, exit code outside D, option without `=`.
        assert_eq!(st(b"\x1b]133;secret\x07"), "\x1b]133;xxxxxx\x07");
        assert_eq!(st(b"\x1b]133;A;12\x07"), "\x1b]133;A;xx\x07");
        assert_eq!(st(b"\x1b]133;D;rm -rf\x07"), "\x1b]133;D;xxxxxx\x07");
    }

    #[test]
    fn osc_9_progress_only_when_numeric() {
        for keep in ["4;1", "4;0;100", "4;3;5"] {
            let seq = format!("\x1b]9;{keep}\x07");
            assert_eq!(st(seq.as_bytes()), seq);
        }
        for text in ["4;", "4;a", "4;1;2;3", "4;1;x", "4", "4;1;", "45;1", "text"] {
            let seq = format!("\x1b]9;{text}\x07");
            let out = st(seq.as_bytes());
            assert_eq!(
                out,
                format!("\x1b]9;{}\x07", "x".repeat(text.len())),
                "{text}"
            );
        }
    }

    #[test]
    fn osc_7501() {
        let input = b"\x1b]7501;state=blocked:app=claude-code:kind=permission:id=a/b:progress=40:\
                      msg=dHJ1c3QgdGhpcyBmb2xkZXI=:title=aGk:note=secret\x07";
        let text = st(input);
        assert!(text.starts_with(
            "\x1b]7501;state=blocked:app=claude-code:kind=permission:id=x/x:progress=40:"
        ));
        // "trust this folder" is 17 bytes: 24 characters with padding.
        assert!(text.contains(":msg=eHh4eHh4eHh4eHh4eHh4eHg=:"), "{text}");
        assert!(text.contains(":title=eHg:xxxxxxxxxxx\x07"), "{text}");
        // Queries survive.
        assert_eq!(s(b"\x1b]7501;?\x1b\\"), b"\x1b]7501;?\x1b\\");
        assert_eq!(st(b"\x1b]7501;state=?\x07"), "\x1b]7501;state=?\x07");
    }

    #[test]
    fn osc_7501_default_deny() {
        // Values outside the known sets, unknown keys, fields without `=`.
        assert_eq!(
            st(b"\x1b]7501;state=secret:kind=my text:progress=12a:app=Bad App\x07"),
            "\x1b]7501;state=xxxxxx:kind=xxxxxxx:progress=xxx:app=xxxxxxx\x07"
        );
        assert_eq!(
            st(b"\x1b]7501;secret:zz=1:msg\x07"),
            "\x1b]7501;xxxxxx:xxxx:xxx\x07"
        );
        let long = format!("\x1b]7501;app={}\x07", "a".repeat(33));
        assert_eq!(
            st(long.as_bytes()),
            format!("\x1b]7501;app={}\x07", "x".repeat(33))
        );
        assert_eq!(
            st(b"\x1b]7501;id=/home/me/x:state=working\x07"),
            "\x1b]7501;id=/xxxx/xx/x:state=working\x07"
        );
        // Bad base64 stays in length.
        assert_eq!(
            st(b"\x1b]7501;state=working:msg=!!!!\x07"),
            "\x1b]7501;state=working:msg=xxxx\x07"
        );
    }

    #[test]
    fn base64_keeps_length_for_non_canonical_values() {
        for value in [
            "",
            "A",
            "AB",
            "ABC",
            "ABCD",
            "AAAA=",
            "AB=",
            "=",
            "==",
            "===",
            "AB==",
            "ABC=",
            "AB=C",
            "A===",
            "ABCDE",
            "ABCDE=",
            "ABCDEF==",
            "ab\u{e9}=",
            "AAAA====",
            "eA==",
            "eA",
            "eHg=",
            "eHg",
            "!!!!",
            "AA AA",
            "====",
            "A=",
        ] {
            let input = format!("\x1b]7501;msg={value}:title={value}\x07");
            let out = scrub(input.as_bytes());
            assert_eq!(out.len(), input.len(), "{value:?}");
            let mut one = Vec::new();
            scrub_b64(value.as_bytes(), &mut one);
            assert_eq!(one.len(), value.len(), "{value:?}");
        }
        let mut out = Vec::new();
        scrub_b64(b"AAAA=", &mut out);
        assert_eq!(out, b"xxxxx");
        out.clear();
        scrub_b64(b"AB=", &mut out);
        assert_eq!(out, b"xxx");
        out.clear();
        scrub_b64(b"=", &mut out);
        assert_eq!(out, b"x");
        out.clear();
        scrub_b64(b"dHJ1c3Q=", &mut out);
        assert_eq!(out, b"eHh4eHg=");
    }

    #[test]
    fn broken_sequences_do_not_panic_or_grow() {
        for input in [
            &b"\x1b"[..],
            b"\x1b[",
            b"\x1b[1;",
            b"\x1b]",
            b"\x1b]7501;state=",
            b"\x1b]0;abc\x1b",
            b"\x1b]0;abc\x1bx",
            b"\x1bP1;2",
            b"\x1bP",
            b"\x1b_",
            b"\x1b_G",
            b"\x1b_G;",
            b"\x1b(",
            b"\x1b]0;\xe2\x9c",
            b"\x1b[\xff\x1b[m",
            b"\x1b]7501;msg=\x07\x1b]7501;msg=A\x07\x1b]7501;msg=AAAAA\x07",
            b"\x1b]133;\x07\x1b]133;D;\x07\x1b]133;;;;\x07\x1b]99;;\x07\x1b]8;;\x07\x1b]9;4;\x07",
        ] {
            let out = scrub(input);
            assert_eq!(out.len(), input.len(), "{input:?}");
        }
    }

    #[test]
    fn base64_helpers() {
        assert_eq!(b64_decoded_len(b"dHJ1c3Q="), Some(5));
        assert_eq!(b64_decoded_len(b"dHJ1c3Q"), Some(5));
        assert_eq!(b64_decoded_len(b""), Some(0));
        assert_eq!(b64_decoded_len(b"A"), None);
        assert_eq!(b64_decoded_len(b"AAAA="), None);
        assert_eq!(b64_decoded_len(b"AB="), None);
        assert_eq!(b64_decoded_len(b"="), None);
        for n in 0..8 {
            let padded = b64_of_x(n, true);
            assert_eq!(b64_decoded_len(&padded), Some(n));
            assert_eq!(b64_of_x(n, false).len(), (n * 4).div_ceil(3));
        }
    }

    #[test]
    fn paths_become_placeholders() {
        assert_eq!(
            scrub_paths("command = claude --add-dir /home/me/x 'a b'\ncwd = /tmp/s\n"),
            "command = claude --add-dir <path> 'a b'\ncwd = <path>\n"
        );
        assert_eq!(
            scrub_paths("0 5 send ls -1 | wc -l\n5 6 expect a/b\n"),
            "0 5 send ls -1 | wc -l\n5 6 expect a/b\n"
        );
        assert_eq!(scrub_paths("x \"/a/b\" y"), "x \"<path>\" y");
    }
}
