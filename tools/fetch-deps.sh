#!/usr/bin/env bash
# Downloads the pinned build inputs once, checks their SHA-256 sums and
# unpacks them into a cache outside the checkout, shared by all checkouts
# and git worktrees. Then it creates `deps/` in this checkout, with links to
# the versions that this checkout pins.
#
# Inputs (ADR 0003, ADR 0004):
#   - Zig 0.17.1: the libghostty-vt build needs Zig 0.17.x exactly.
#   - libghostty-vt 1.0.2: the source tarball and the tarball with its Zig
#     package dependencies, so that the build needs no network.
#
# The network is used only for files that are not in the cache yet. The
# script prints nothing when there is nothing to do.
# SAT_DEPS_CACHE changes the cache directory (default ~/.cache/sat).
# The sums come from https://ziglang.org/download/index.json and
# https://release.files.ghostty.org/libghostty-vt/1.0.2/SHA256SUMS.
set -euo pipefail

zig_version=0.17.1
zig_sha256=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
vt_version=1.0.2
vt_sha256=1dcafa8a3357f3a6bbf4f2696e61de611400c5469518716793dfffd35f008b3e
vt_deps_sha256=c56156dbea82fdf71f13bf0d704cdf4393b6a04208d7f9691e0d7f60c7f9ca4d

if [[ $(uname -m) != x86_64 ]]; then
    echo "error: tools/fetch-deps.sh pins only x86_64 Linux builds (this is $(uname -m))" >&2
    exit 1
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cache="${SAT_DEPS_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/sat}"
downloads="$cache/downloads"
unpacked="$cache/deps"
mkdir -p "$downloads" "$unpacked"

# Checkouts and worktrees share the cache: one run at a time.
exec 9>"$cache/.lock"
flock 9

# Leftovers of interrupted runs. No other run can use them: we hold the lock.
rm -rf "$downloads"/*.part.* "$unpacked"/.staging-*

# fetch URL SHA256: download URL into the cache unless a file with the
# right sum is there already.
fetch() {
    local url=$1 sum=$2
    local file part
    file="$downloads/$(basename "$url")"
    if [[ -f $file ]] && echo "$sum  $file" | sha256sum --check --status; then
        return
    fi
    echo "Downloading $url"
    part="$(mktemp "$file.part.XXXXXX")"
    if ! curl --fail --location --retry 3 --silent --show-error --output "$part" "$url"; then
        rm -f "$part"
        exit 1
    fi
    if ! echo "$sum  $part" | sha256sum --check --status; then
        rm -f "$part"
        echo "error: SHA-256 mismatch for $url" >&2
        exit 1
    fi
    mv -f "$part" "$file"
}

# unpack ARCHIVE DIR SHA256: unpack ARCHIVE (one top-level directory named
# DIR) into the cache, unless DIR is there and its stamp file says that it
# came from an archive with this sum.
unpack() {
    local archive=$1 dir=$2 sum=$3
    local target="$unpacked/$dir" stamp="$unpacked/$dir.sha256"
    if [[ -d $target && -f $stamp && $(<"$stamp") == "$sum" ]]; then
        return
    fi
    echo "Unpacking $archive"
    local staging
    staging="$(mktemp -d "$unpacked/.staging-$dir.XXXXXX")"
    tar --extract --file "$downloads/$archive" --directory "$staging"
    if [[ ! -d $staging/$dir ]]; then
        rm -rf "$staging"
        echo "error: $archive does not contain the directory $dir" >&2
        exit 1
    fi
    rm -f "$stamp"
    rm -rf "$target"
    mv "$staging/$dir" "$target"
    rm -rf "$staging"
    echo "$sum" >"$stamp"
}

zig_dir="zig-x86_64-linux-$zig_version"
fetch "https://ziglang.org/download/$zig_version/$zig_dir.tar.xz" "$zig_sha256"
unpack "$zig_dir.tar.xz" "$zig_dir" "$zig_sha256"

vt_dir="libghostty-vt-$vt_version"
vt_url="https://release.files.ghostty.org/libghostty-vt/$vt_version"
fetch "$vt_url/$vt_dir.tar.gz" "$vt_sha256"
fetch "$vt_url/$vt_dir-deps.tar.gz" "$vt_deps_sha256"
unpack "$vt_dir.tar.gz" "$vt_dir" "$vt_sha256"
unpack "$vt_dir-deps.tar.gz" "$vt_dir-deps" "$vt_deps_sha256"

# deps/ belongs to this checkout: its links point at the versions that this
# checkout pins, whatever other checkouts pin. .cargo/config.toml uses the
# link names, which do not change with the versions.
deps="$root/deps"
if [[ -L $deps ]]; then
    rm "$deps"
fi
mkdir -p "$deps"
link() {
    local target=$1 name=$2
    if [[ $(readlink "$deps/$name" 2>/dev/null) != "$target" ]]; then
        ln -sfn "$target" "$deps/$name"
        echo "deps/$name -> $target"
    fi
}
link "$unpacked/$zig_dir" zig
link "$unpacked/$vt_dir" libghostty-vt
link "$unpacked/$vt_dir-deps" libghostty-vt-deps
