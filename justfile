# Developer commands. Run `just --list` for an overview.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Prefer the rustup toolchain over the older system cargo in /usr/bin.
export PATH := env_var('HOME') + "/.cargo/bin:" + env_var('PATH')

default: check

# Run every check that must pass before a commit. The tests run last, so a failing test does not skip the other steps.
check: deps fmt-check lint deny test

# Download (once) the pinned Zig and libghostty-vt sources into ~/.cache/sat and link them in deps/.
deps:
    @mkdir -p tmp
    @tools/fetch-deps.sh

# Format all code.
fmt:
    cargo fmt --all

# Fail if code is not formatted.
fmt-check:
    cargo fmt --all -- --check

# Run clippy on all crates and targets; warnings are errors.
lint: deps
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Run all tests. A failing test binary does not stop the others.
test: deps
    cargo test --workspace --locked --no-fail-fast

# Check dependency licenses, bans and sources (offline).
deny:
    cargo deny --offline check licenses bans sources

# Check security advisories (needs network).
audit:
    cargo deny check advisories

# Build the release binary.
build: deps
    cargo build --release --locked -p sat

# Build and run sat. The binary runs directly, not through cargo, so that sat and its shells get neither cargo's environment (.cargo/config.toml) nor the memory limit of the test runner.
run *ARGS: build
    target/release/sat {{ARGS}}
