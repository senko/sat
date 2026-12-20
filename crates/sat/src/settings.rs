//! The effective settings: the config file (`sat_core::config`) turned
//! into what the terminal widgets and sessions need. This is the one place
//! that holds them. [`init`] reads the file once at startup; [`get`] gives
//! the result to every terminal, so they all start with the same settings. Changes to the file apply at the next start.

use std::sync::OnceLock;

use sat_core::config::{self, Config, CursorStyle, LinkCommand};
use sat_term::{ScreenOptions, frame::CursorShape, frame::Rgb};

/// What the config file decides. Unset values are `None` or the default
/// of the layer that uses them (the font comes from GNOME then).
#[derive(Debug, Clone, Default)]
pub(crate) struct Settings {
    /// `font-family`, if set.
    pub(crate) font_family: Option<String>,
    /// `font-size` in points, if set.
    pub(crate) font_size: Option<f32>,
    /// The settings of every new screen (scrollback, colors, cursor).
    pub(crate) screen: ScreenOptions,
    /// `link-command`, if set: the program that opens links instead of
    /// GNOME's default application ([`crate::opener`]).
    pub(crate) link_command: Option<LinkCommand>,
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

impl Settings {
    /// Builds the settings from a parsed config.
    pub(crate) fn from_config(config: &Config) -> Self {
        let mut screen = ScreenOptions::default();
        if let Some(lines) = config.scrollback_lines {
            screen.scrollback_lines = lines;
        }
        if let Some(bytes) = config.image_storage_limit {
            screen.image_storage_limit = bytes;
        }
        let color = |c: config::Rgb| Rgb::new(c.r, c.g, c.b);
        screen.foreground = config.foreground.map(color);
        screen.background = config.background.map(color);
        screen.palette = config
            .palette
            .iter()
            .map(|(&i, &c)| (i, color(c)))
            .collect();
        if let Some(style) = config.cursor_style {
            screen.cursor_shape = match style {
                CursorStyle::Block => CursorShape::Block,
                CursorStyle::Bar => CursorShape::Bar,
                CursorStyle::Underline => CursorShape::Underline,
            };
        }
        Self {
            font_family: config.font_family.clone(),
            font_size: config.font_size,
            screen,
            link_command: config.link_command.clone(),
        }
    }
}

/// Reads the config file and stores the settings. Logs each problem with
/// `warn!`; the defaults apply for the lines that sat cannot use. Call it
/// once, before the first terminal. A second call keeps the first result.
pub(crate) fn init() {
    let (path, config, diagnostics) = config::load();
    let shown = path
        .as_ref()
        .map_or_else(|| "the config file".to_owned(), |p| p.display().to_string());
    for d in &diagnostics {
        log::warn!("{shown}: {d}");
    }
    if let Some(path) = &path {
        log::debug!("config file {}: {config:?}", path.display());
    }
    let _ = SETTINGS.set(Settings::from_config(&config));
}

/// The settings. Without [`init`] (unit tests) they are the defaults.
pub(crate) fn get() -> &'static Settings {
    SETTINGS.get_or_init(Settings::default)
}

#[cfg(test)]
mod tests {
    use sat_term::frame::{DEFAULT_BACKGROUND, DEFAULT_FOREGROUND};

    use super::*;

    #[test]
    fn empty_config_gives_the_screen_defaults() {
        let s = Settings::from_config(&Config::default());
        assert_eq!(s.screen, ScreenOptions::default());
        assert_eq!((s.font_family, s.font_size), (None, None));
        assert_eq!(s.link_command, None);
    }

    #[test]
    fn config_values_reach_the_settings() {
        let (config, d) = config::parse(
            b"font-family = Mono\nfont-size = 9.5\nbackground = #010203\nforeground = 040506\n\
              palette = 3=#0a0b0c\ncursor-style = underline\nscrollback-lines = 50\n\
              link-command = firefox --private-window %s",
        );
        assert_eq!(d, []);
        let s = Settings::from_config(&config);
        assert_eq!(s.font_family.as_deref(), Some("Mono"));
        assert_eq!(s.font_size, Some(9.5));
        assert_eq!(s.screen.background, Some(Rgb::new(1, 2, 3)));
        assert_eq!(s.screen.foreground, Some(Rgb::new(4, 5, 6)));
        assert_eq!(s.screen.palette, [(3, Rgb::new(10, 11, 12))]);
        assert_eq!(s.screen.cursor_shape, CursorShape::Underline);
        assert_eq!(s.screen.scrollback_lines, 50);
        let command = s.link_command.expect("the link command");
        assert_eq!(
            command.args("https://a.example/"),
            ["firefox", "--private-window", "https://a.example/"]
        );
    }

    /// The example config file (docs/config.example).
    const EXAMPLE: &str = include_str!("../../../docs/config.example");

    /// The key lines of the example without their `#`: the lines that
    /// start with `#` and a lowercase letter.
    fn example_key_lines() -> String {
        EXAMPLE
            .lines()
            .filter_map(|line| line.strip_prefix('#'))
            .filter(|rest| rest.starts_with(|c: char| c.is_ascii_lowercase()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_example_config_changes_nothing_as_it_is() {
        assert_eq!(
            config::parse(EXAMPLE.as_bytes()),
            (Config::default(), vec![])
        );
    }

    #[test]
    fn the_example_config_shows_every_key_and_the_defaults() {
        let (config, d) = config::parse(example_key_lines().as_bytes());
        assert_eq!(d, [], "every key line works without its #");
        let s = Settings::from_config(&config);
        let defaults = ScreenOptions::default();
        // No `..`: a new key does not compile until it is handled here and
        // added to the example.
        let Config {
            font_family,
            font_size,
            background,
            foreground,
            palette,
            cursor_style,
            scrollback_lines,
            image_storage_limit,
            link_command,
        } = config;
        // Keys whose default is a value: the key line shows the default.
        assert!(background.is_some() && foreground.is_some());
        assert_eq!(s.screen.background, Some(DEFAULT_BACKGROUND));
        assert_eq!(s.screen.foreground, Some(DEFAULT_FOREGROUND));
        assert!(cursor_style.is_some());
        assert_eq!(s.screen.cursor_shape, defaults.cursor_shape);
        assert_eq!(scrollback_lines, Some(defaults.scrollback_lines));
        assert_eq!(image_storage_limit, Some(defaults.image_storage_limit));
        assert_eq!(s.screen.image_storage_limit, defaults.image_storage_limit);
        // Keys whose default comes from GNOME, libghostty-vt or GIO: the
        // key line is an example.
        assert!(font_family.is_some() && font_size.is_some());
        assert!(!palette.is_empty() && link_command.is_some());
    }
}
