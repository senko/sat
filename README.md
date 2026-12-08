# sat

A terminal for GNOME with a sidebar of shells grouped in projects. It uses
[libghostty-vt](https://ghostty.org) for terminal emulation and GTK 4 with
libadwaita for the UI. Linux only.

Status: early development. See [docs/roadmap.md](docs/roadmap.md).

## Build

Requirements (Debian 13):

```sh
sudo apt install libgtk-4-dev libadwaita-1-dev just curl xz-utils
```

and Rust (with rustup; the version is pinned in `rust-toolchain.toml`) and
`cargo-deny` for `just check`.

```sh
just deps       # download Zig 0.17.1 and libghostty-vt 1.0.2 once (~/.cache/sat)
just run        # build and run
just check      # format, lints, license checks, tests
just install    # install to ~/.local/bin/sat with a desktop file (GNOME overview)
just uninstall  # remove what `just install` installed
```

Configuration: `~/.config/sat/config`, see [docs/config.md](docs/config.md).

## Documentation

- [docs/product.md](docs/product.md): what sat does.
- [docs/architecture.md](docs/architecture.md): how it is built.
- [docs/adr/](docs/adr/): design decisions.
- [CLAUDE.md](CLAUDE.md): the development workflow.

## License

MIT. See [LICENSE](LICENSE) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
