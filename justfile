# Developer commands. Run `just --list` for an overview.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Prefer the rustup toolchain over the older system cargo in /usr/bin.
export PATH := env_var('HOME') + "/.cargo/bin:" + env_var('PATH')

# The PATH that just started with, for `run`: sat and its shells must not see the cargo directory in front.
original_path := env_var('PATH')

default: check

# Run every check that must pass before a commit. The tests run last, so a failing test does not skip the other steps.
check: deps fmt-check lint deny desktop-check test

# Download (once) the pinned Zig and libghostty-vt sources into ~/.cache/sat and link them in deps/, and the crates of Cargo.lock for all platforms: cargo-deny reads the manifests of crates that no Linux build downloads (Windows).
deps:
    @mkdir -p tmp
    @tools/fetch-deps.sh
    @cargo fetch --locked

# Format all code.
fmt:
    cargo fmt --all

# Fail if code is not formatted.
fmt-check:
    cargo fmt --all -- --check

# Run clippy on all crates and targets; warnings are errors.
lint: deps
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Tests that CI skips (`cargo test` arguments): they fail on the slow CI runners because of timing that the test cannot control. docs/testing.md, "Flaky tests", gives the reasons.
ci_skip := "--skip the_button_opens_the_dialog_with_the_name_selected"

# Run all tests. A failing test binary does not stop the others. With CI=true (GitHub Actions), skip the tests in ci_skip.
test: deps
    cargo test --workspace --locked --no-fail-fast {{ if env_var_or_default("CI", "") == "true" { "-- " + ci_skip } else { "" } }}

# Check dependency licenses, bans and sources (offline).
deny: deps
    cargo deny --offline check licenses bans sources

# Check security advisories (needs network).
audit:
    cargo deny check advisories

# Build the release binary.
build: deps
    cargo build --release --locked -p sat

# Build and run sat. The binary runs directly, not through cargo, so that sat and its shells get neither cargo's environment (.cargo/config.toml) nor the memory limit of the test runner.
run *ARGS: build
    env PATH={{quote(original_path)}} target/release/sat {{ARGS}}

# Validate the desktop file template (offline; writes only to tmp/).
desktop-check:
    @mkdir -p tmp
    tools/render-desktop.sh /usr/bin/sat tmp/net.senko.Sat.desktop

# Build the release binary and install it with a desktop file, so that sat starts from the GNOME application overview. Installs to $HOME/.local/bin/sat and $XDG_DATA_HOME/applications (default $HOME/.local/share/applications). Does not run sat.
install: build
    #!/usr/bin/env bash
    set -euo pipefail
    bin_dir="$HOME/.local/bin"
    apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    mkdir -p "$bin_dir" "$apps_dir"
    # Render (and validate) the desktop file first, outside the
    # applications directory: a path that it cannot hold stops the install
    # before anything is copied.
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    tools/render-desktop.sh "$bin_dir/sat" "$work/net.senko.Sat.desktop"
    # Write to temporary names and rename, so that a running sat does not
    # fail with "text file busy" and a failed copy leaves the old files.
    install -m 755 target/release/sat "$bin_dir/.sat.new"
    mv -f "$bin_dir/.sat.new" "$bin_dir/sat"
    install -m 644 "$work/net.senko.Sat.desktop" "$apps_dir/.net.senko.Sat.desktop.new"
    mv -f "$apps_dir/.net.senko.Sat.desktop.new" "$apps_dir/net.senko.Sat.desktop"
    update-desktop-database "$apps_dir" 2>/dev/null || true
    echo "installed $bin_dir/sat and $apps_dir/net.senko.Sat.desktop"

# Remove what `just install` installed.
uninstall:
    #!/usr/bin/env bash
    set -euo pipefail
    apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    rm -f "$HOME/.local/bin/sat" "$apps_dir/net.senko.Sat.desktop"
    update-desktop-database "$apps_dir" 2>/dev/null || true
    echo "removed sat from $HOME/.local/bin and $apps_dir"
