//! The terminal font: the one place that decides which font sat uses.
//!
//! Default: GNOME's monospace font (`org.gnome.desktop.interface`, key
//! `monospace-font-name`). Without that schema (not GNOME), "Monospace 11".
//! The config file overrides the family and the size separately
//! (`font-family`, `font-size`; [`crate::settings`]); a part that the file
//! does not set comes from the GNOME font.

use gtk::{gio, gio::prelude::*, pango};

/// The font when GNOME's setting is missing or unusable.
const FALLBACK_FONT: &str = "Monospace 11";

/// The size in points when the font name has none.
const DEFAULT_SIZE_PT: i32 = 11;

/// The GSettings schema and key of GNOME's monospace font.
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";
const MONOSPACE_KEY: &str = "monospace-font-name";

/// The size range of a terminal font in points: the range that the config
/// accepts. The font size shortcuts stay inside it.
pub(crate) const SIZE_RANGE_PT: std::ops::RangeInclusive<f32> =
    sat_core::config::FONT_SIZE_RANGE.0..=sat_core::config::FONT_SIZE_RANGE.1;

/// The step of the font size shortcuts, in points.
const SIZE_STEP_PT: f32 = 1.0;

/// The size after a font size shortcut: one step from `current`, kept in
/// [`SIZE_RANGE_PT`]; `Reset` gives `base`.
pub(crate) fn next_size(current: f32, change: crate::input::FontSizeChange, base: f32) -> f32 {
    use crate::input::FontSizeChange::{Larger, Reset, Smaller};
    let size = match change {
        Larger => current + SIZE_STEP_PT,
        Smaller => current - SIZE_STEP_PT,
        Reset => base,
    };
    size.clamp(*SIZE_RANGE_PT.start(), *SIZE_RANGE_PT.end())
}

/// The font that terminals use.
pub(crate) fn terminal_font() -> pango::FontDescription {
    let name = gnome_monospace_font();
    if name.is_none() {
        log::debug!("no GNOME monospace font setting; using {FALLBACK_FONT}");
    }
    let settings = crate::settings::get();
    with_overrides(
        parse_font(name.as_deref().unwrap_or(FALLBACK_FONT)),
        settings.font_family.as_deref(),
        settings.font_size,
    )
}

/// Replaces the family and the size of `desc` where the config sets them.
/// Weight and style of the base font stay.
fn with_overrides(
    mut desc: pango::FontDescription,
    family: Option<&str>,
    size_pt: Option<f32>,
) -> pango::FontDescription {
    if let Some(family) = family {
        desc.set_family(family);
    }
    if let Some(size) = size_pt {
        // The config guarantees a size in [`SIZE_RANGE_PT`]; Pango sizes are in
        // 1/1024 points.
        desc.set_size((size * pango::SCALE as f32).round() as i32);
    }
    desc
}

/// Reads GNOME's monospace font name, if the schema is installed.
fn gnome_monospace_font() -> Option<String> {
    let source = gio::SettingsSchemaSource::default()?;
    let schema = source.lookup(INTERFACE_SCHEMA, true)?;
    if !schema.has_key(MONOSPACE_KEY) {
        return None;
    }
    let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    Some(settings.string(MONOSPACE_KEY).into())
}

/// Parses a Pango font name ("Family Size"). A name without a family
/// uses the fallback family; a name without a usable size gets
/// [`DEFAULT_SIZE_PT`].
pub(crate) fn parse_font(name: &str) -> pango::FontDescription {
    let mut desc = pango::FontDescription::from_string(name);
    if desc.family().is_none_or(|f| f.trim().is_empty()) {
        desc.set_family("Monospace");
    }
    // A size outside the config's range is a broken setting.
    let max = (*SIZE_RANGE_PT.end() * pango::SCALE as f32).round() as i32;
    if desc.size() <= 0 || desc.size() > max {
        desc.set_size(DEFAULT_SIZE_PT * pango::SCALE);
    }
    desc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_name_with_family_and_size() {
        let d = parse_font("DejaVu Sans Mono Bold 13");
        assert_eq!(d.family().as_deref(), Some("DejaVu Sans Mono"));
        assert_eq!(d.size(), 13 * pango::SCALE);
        assert_eq!(d.weight(), pango::Weight::Bold);
    }

    #[test]
    fn config_overrides_family_and_size_separately() {
        let base = || parse_font("Cantarell Bold 13");
        let d = with_overrides(base(), Some("Fira Code"), None);
        assert_eq!(d.family().as_deref(), Some("Fira Code"));
        assert_eq!(d.size(), 13 * pango::SCALE);
        assert_eq!(d.weight(), pango::Weight::Bold);
        let d = with_overrides(base(), None, Some(9.5));
        assert_eq!(d.family().as_deref(), Some("Cantarell"));
        assert_eq!(d.size(), 9 * pango::SCALE + pango::SCALE / 2);
        let d = with_overrides(base(), None, None);
        assert_eq!(d.size(), 13 * pango::SCALE);
    }

    #[test]
    fn size_steps_stay_in_range() {
        use crate::input::FontSizeChange::{Larger, Reset, Smaller};
        assert_eq!(next_size(11.0, Larger, 11.0), 12.0);
        assert_eq!(next_size(11.0, Smaller, 11.0), 10.0);
        assert_eq!(next_size(9.5, Larger, 11.0), 10.5);
        assert_eq!(next_size(30.0, Reset, 11.0), 11.0);
        assert_eq!(next_size(1.0, Smaller, 11.0), 1.0);
        assert_eq!(next_size(1.5, Smaller, 11.0), 1.0);
        assert_eq!(next_size(200.0, Larger, 11.0), 200.0);
    }

    #[test]
    fn missing_parts_get_defaults() {
        let d = parse_font("");
        assert_eq!(d.family().as_deref(), Some("Monospace"));
        assert_eq!(d.size(), DEFAULT_SIZE_PT * pango::SCALE);
        let d = parse_font("Source Code Pro");
        assert_eq!(d.size(), DEFAULT_SIZE_PT * pango::SCALE);
        let d = parse_font("Mono 9999");
        assert_eq!(d.size(), DEFAULT_SIZE_PT * pango::SCALE);
    }
}
