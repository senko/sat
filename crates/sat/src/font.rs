//! The terminal font: the one place that decides which font sat uses.
//!
//! Default: GNOME's monospace font (`org.gnome.desktop.interface`, key
//! `monospace-font-name`). Without that schema (not GNOME), "Monospace 11".
//! The config file (M1 plan item 8) will override this here.

use gtk::{gio, gio::prelude::*, pango};

/// The font when GNOME's setting is missing or unusable.
const FALLBACK_FONT: &str = "Monospace 11";

/// The size in points when the font name has none.
const DEFAULT_SIZE_PT: i32 = 11;

/// The GSettings schema and key of GNOME's monospace font.
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";
const MONOSPACE_KEY: &str = "monospace-font-name";

/// The font that terminals use.
pub(crate) fn terminal_font() -> pango::FontDescription {
    let name = gnome_monospace_font();
    if name.is_none() {
        log::debug!("no GNOME monospace font setting; using {FALLBACK_FONT}");
    }
    parse_font(name.as_deref().unwrap_or(FALLBACK_FONT))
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
    // Sizes from 1 pt to 200 pt; anything else is a broken setting.
    let max = 200 * pango::SCALE;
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
