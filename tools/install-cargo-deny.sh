#!/usr/bin/env bash
# Installs the pinned cargo-deny release binary into DIR, after a check of
# its SHA-256 sum. CI uses it (ADR 0020); developers can use it too.
# Usage: tools/install-cargo-deny.sh DIR
#
# The sum comes from the .sha256 file of the release:
# https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.20.2
set -euo pipefail

version=0.20.2
sha256=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f

dir=${1:?usage: install-cargo-deny.sh DIR}

if [[ $(uname -m) != x86_64 ]]; then
    echo "error: tools/install-cargo-deny.sh pins only the x86_64 Linux build (this is $(uname -m))" >&2
    exit 1
fi

name="cargo-deny-$version-x86_64-unknown-linux-musl"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

curl --fail --location --retry 3 --silent --show-error \
    --output "$work/$name.tar.gz" \
    "https://github.com/EmbarkStudios/cargo-deny/releases/download/$version/$name.tar.gz"
if ! echo "$sha256  $work/$name.tar.gz" | sha256sum --check --status; then
    echo "error: SHA-256 mismatch for $name.tar.gz" >&2
    exit 1
fi
tar --extract --file "$work/$name.tar.gz" --directory "$work"
mkdir -p "$dir"
install -m 755 "$work/$name/cargo-deny" "$dir/cargo-deny"
echo "installed $dir/cargo-deny ($version)"
