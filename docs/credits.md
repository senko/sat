# Credits

Sources of ideas: documents and projects that sat's design learned from.
No code is copied from them (ground rules, requirement 6). Libraries that
sat uses are in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

| Source | What sat took from it |
|--------|----------------------|
| [libghostty-vt documentation](https://lib.ghostty.org/vt/) and `PACKAGING-LIBGHOSTTY.md` (libghostty-vt 1.0.2) | How to build the library offline from the release tarballs; the API and effect callbacks. |
| [libghostty-rs README](https://github.com/uzaaft/libghostty-rs) | The build-script variables for a local source and package directory. |
| [Mitchell Hashimoto, "Libghostty Is Coming"](https://mitchellh.com/writing/libghostty-is-coming) | The libghostty roadmap: libghostty-vt first, rendering and GTK widgets later. |
| [patrick91/cherry issue #9](https://github.com/patrick91/cherry/issues/9) | A survey of Linux projects that embed Ghostty (limux, cmux-gtk, forgetty) and of the forks they use. |
| Ghostty's config file syntax (`key = value`) and default keybindings | The format of sat's config file; keybinding conventions. |
| Ghostty's documentation and behaviour (1.2.3) | Drawing box-drawing characters in code when the font leaves gaps; grapheme clustering on by default (`grapheme-width-method`). No code read. The Ghostty binary served as the throughput comparison in the M1 survey. |
| [pty-process](https://crates.io/crates/pty-process) 0.5.4 source | Checked how it makes the child a session leader with a controlling terminal (ADR 0007). It is also a dependency. |
