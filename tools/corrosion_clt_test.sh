#!/usr/bin/env bash
# B1: libdol.dylib must not link against the Command Line Tools SDK that Corrosion hard-codes on
# macOS (cmake/corrosion_macos_sdk.cmake). Configures tools/corrosion_clt_test/ for a macOS Rust
# target on any host (configure only, nothing is built) and reads the generated link line.
# Needs the Rust target aarch64-apple-darwin (rustup target add aarch64-apple-darwin) and either
# network for Corrosion v0.6.1 or CORROSION_SRC=<a Corrosion checkout>.
# PB_APPLY_FIX=OFF shows the failure the fix removes.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
args=(-S tools/corrosion_clt_test -B "$out" -G Ninja
    -DRust_CARGO_TARGET=aarch64-apple-darwin
    -DPB_APPLY_FIX="${PB_APPLY_FIX:-ON}")
if [ -n "${CORROSION_SRC:-}" ]; then
    args+=(-DFETCHCONTENT_SOURCE_DIR_CORROSION="$CORROSION_SRC")
fi
cmake "${args[@]}" >"$out/configure.log" 2>&1 || { cat "$out/configure.log"; exit 1; }
link=$(grep -A3 "^build libprobe" "$out/build.ninja" | grep "LINK_LIBRARIES\|LINK_PATH" || true)
if [ -z "$link" ]; then
    echo "FAIL: no link line for libprobe in build.ninja"
    exit 1
fi
if grep -q "CommandLineTools" <<<"$link"; then
    echo "FAIL: link line has the Command Line Tools SDK:"
    echo "$link"
    exit 1
fi
if ! grep -q "libnod.a" <<<"$link"; then
    echo "FAIL: link line does not link nod:"
    echo "$link"
    exit 1
fi
echo "ok: probe links nod without the Command Line Tools SDK"
