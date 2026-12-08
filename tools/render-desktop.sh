#!/usr/bin/env bash
# Renders data/net.senko.Sat.desktop.in: replaces @BIN@ with the absolute
# path of the binary and validates the result with desktop-file-validate.
# Usage: tools/render-desktop.sh BINARY_PATH OUTPUT_FILE
# Needs no network and writes only OUTPUT_FILE.
set -euo pipefail

bin=${1:?usage: render-desktop.sh BINARY_PATH OUTPUT_FILE}
out=${2:?usage: render-desktop.sh BINARY_PATH OUTPUT_FILE}
template="$(dirname "$0")/../data/net.senko.Sat.desktop.in"

case $bin in
    /*) ;;
    *) echo "render-desktop.sh: the binary path must be absolute: $bin" >&2; exit 1 ;;
esac
# An Exec value with spaces or quoting characters needs escaping rules that
# the installer does not implement; `%` starts a field code (%f, %u).
case $bin in
    *[[:space:]\"\'\`\$\\\;\<\>\&\|\*\?\#\(\)%]*)
        echo "render-desktop.sh: unsupported character in the path: $bin" >&2
        exit 1
        ;;
esac

content=$(<"$template")
printf '%s\n' "${content//@BIN@/$bin}" > "$out"
desktop-file-validate "$out"
