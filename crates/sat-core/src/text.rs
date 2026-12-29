//! Text rules for strings that sat shows and saves: terminal titles and
//! project names (one character filter for both), project directories and
//! project commands.

/// The most characters of a project name.
pub const MAX_NAME_CHARS: usize = 200;

/// The most characters of a project directory (the usual `PATH_MAX` is
/// 4096 bytes).
pub const MAX_DIR_CHARS: usize = 4096;

/// The most characters of a project command.
pub const MAX_COMMAND_CHARS: usize = 4096;

/// The name of a new project (product requirement 3).
pub const DEFAULT_PROJECT_NAME: &str = "New Project";

/// True for characters that a program or a file must not put into a title
/// or a name that sat shows: control characters (Cc), the bidi controls
/// and other invisible format characters (Cf: U+061C, U+200B–U+200F,
/// U+202A–U+202E, U+2060–U+206F, U+FEFF), and the line and paragraph
/// separators (Zl, Zp: U+2028, U+2029). Bidi controls can reorder the
/// visible text and spoof it (Unicode TR #9,
/// <https://www.unicode.org/reports/tr9/>).
pub fn is_hidden_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Removes the characters of [`is_hidden_or_control`] from `raw` and keeps
/// at most `max_chars` of the rest.
pub fn strip_hidden(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|&c| !is_hidden_or_control(c))
        .take(max_chars)
        .collect()
}

/// Cleans a project name: [`strip_hidden`] with [`MAX_NAME_CHARS`], then
/// trims. `None` when nothing is left.
pub fn clean_name(raw: &str) -> Option<String> {
    let cleaned = strip_hidden(raw, MAX_NAME_CHARS);
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Checks a project directory. It must not be empty, must not contain NUL
/// (a path cannot), and must have at most [`MAX_DIR_CHARS`] characters. The
/// text is kept as is: a directory may contain any other character, and
/// whether it exists is the caller's question.
pub fn clean_dir(raw: &str) -> Option<String> {
    let ok = !raw.is_empty() && !raw.contains('\0') && raw.chars().count() <= MAX_DIR_CHARS;
    ok.then(|| raw.to_owned())
}

/// Trims and checks a project command, one command line for the user's
/// shell. An empty result means "no command" (the project runs the shell).
/// `None` for a command that sat cannot use: with a character of
/// [`is_hidden_or_control`] (a line break, a tab, a bidi control: what runs
/// would not be what the user sees) or longer than [`MAX_COMMAND_CHARS`].
pub fn clean_command(raw: &str) -> Option<String> {
    let command = raw.trim();
    let ok =
        !command.chars().any(is_hidden_or_control) && command.chars().count() <= MAX_COMMAND_CHARS;
    ok.then(|| command.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_control_and_bidi() {
        assert_eq!(strip_hidden("a\x1b[31mb\nc\u{7}d\u{9b}e", 50), "a[31mbcde");
        assert_eq!(
            strip_hidden(
                "ab\u{202e}cd\u{2029}x\u{2066}y\u{2069}\u{200f}z\u{feff}\u{061c}",
                50
            ),
            "abcdxyz"
        );
    }

    #[test]
    fn caps_in_characters() {
        let wide = "é".repeat(500);
        assert_eq!(strip_hidden(&wide, 10).chars().count(), 10);
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  my project \t").as_deref(), Some("my project"));
        assert_eq!(clean_name("\u{202e}\x07  "), None);
        assert_eq!(clean_name(""), None);
        let long = "x".repeat(500);
        assert_eq!(clean_name(&long).map(|s| s.chars().count()), Some(200));
    }

    #[test]
    fn directories() {
        assert_eq!(clean_dir("/home/u").as_deref(), Some("/home/u"));
        assert_eq!(clean_dir("/a\nb").as_deref(), Some("/a\nb"));
        assert_eq!(clean_dir(""), None);
        assert_eq!(clean_dir("/a\0b"), None);
        assert_eq!(clean_dir(&"x".repeat(MAX_DIR_CHARS + 1)), None);
        assert!(clean_dir(&"x".repeat(MAX_DIR_CHARS)).is_some());
    }

    #[test]
    fn commands() {
        let line = r#"FOO="a b" ssh -t host 'cd /srv && exec bash' | cat ✓"#;
        assert_eq!(clean_command(line).as_deref(), Some(line));
        assert_eq!(clean_command("  htop \t\n").as_deref(), Some("htop"));
        // No command.
        for empty in ["", "   ", "\t\n"] {
            assert_eq!(clean_command(empty).as_deref(), Some(""), "{empty:?}");
        }
        for bad in [
            "a\nb",
            "a\tb",
            "a\0b",
            "a\x1b[31m",
            "a\u{202e}b",
            "\u{200b}",
        ] {
            assert_eq!(clean_command(bad), None, "{bad:?}");
        }
        assert_eq!(clean_command(&"x".repeat(MAX_COMMAND_CHARS + 1)), None);
        assert!(clean_command(&"é".repeat(MAX_COMMAND_CHARS)).is_some());
    }
}
