#!/usr/bin/env sh
# Materialize the pinned crates that `[patch.crates-io]` points at; only their diffs are committed.
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# Apply relative to each extracted crate, without discovering the parent repo.
export GIT_CEILING_DIRECTORIES="$repo_root/vendor"

# $1 crate, $2 version, $3 sha256 of its .crate archive, $4 patch file under patches/.
vendor_crate() {
    crate=$1 version=$2 checksum=$3
    checkout="$repo_root/vendor/$crate"
    patch_file="$repo_root/patches/$4"

    if [ -d "$checkout" ]; then
        # The first `version` of a published manifest is the package's own.
        if [ "$(grep -m1 '^version = ' "$checkout/Cargo.toml")" = "version = \"$version\"" ] &&
            git -C "$checkout" apply --reverse --check "$patch_file" 2>/dev/null; then
            echo "$crate patch already applied at $version"
            return
        fi
        echo "Unexpected $crate checkout; move or remove vendor/$crate and rerun." >&2
        exit 1
    fi

    mkdir -p "$repo_root/vendor"
    temporary=$(mktemp -d "$repo_root/vendor/.$crate.XXXXXX")
    trap 'rm -rf "$temporary"' EXIT HUP INT TERM
    curl --fail --location --retry 3 --silent --show-error \
        "https://static.crates.io/crates/$crate/$crate-$version.crate" \
        --output "$temporary/source.crate"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$temporary/source.crate")
    else
        actual=$(shasum -a 256 "$temporary/source.crate")
    fi
    if [ "${actual%% *}" != "$checksum" ]; then
        echo "$crate archive checksum mismatch" >&2
        exit 1
    fi
    tar -xzf "$temporary/source.crate" -C "$temporary"
    git -C "$temporary/$crate-$version" apply "$patch_file"
    mv "$temporary/$crate-$version" "$checkout"
    rm -rf "$temporary"
    trap - EXIT HUP INT TERM
    echo "$crate patch applied at $version"
}

vendor_crate tiny-skia 0.12.0 47ffee5eaaf5527f630fb0e356b90ebdec84d5d18d937c5e440350f88c5a91ea tiny-skia-edges.patch
