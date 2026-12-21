# B1: macOS CI link failure, `[code=1] libdol.dylib`

Run https://github.com/mariopartyrd/partyboard/actions/runs/40585626976 (upstream main, cccbf87e,
runner image macos-26-arm64 20261021.0445.8, Xcode 26.6).

## Cause

The libdol.dylib link line has `-L/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib` and an
rpath to it. Nothing in partyboard or aurora sets that: Corrosion (v0.6.x, pulled in by nod, which
aurora builds with `AURORA_NOD_PROVIDER=vendor` in the `x-macos-ci` presets) hard-codes it as
`INTERFACE_LINK_DIRECTORIES` on every imported Rust target on macOS (`Corrosion.cmake`, the
`is_macos` branches of `_corrosion_add_library_target`). ld searches `-L` dirs before the sysroot, so
-lSystem/-lc/-lm/-lpthread/-lc++ came from the Command Line Tools SDK. On that image the CLT SDK
was MacOSX27.0, newer than the Xcode 26.6 linker, and its `.tbd` files list `arm64e.x1-macos`,
which that ld rejects: `tapi error: malformed file ... unknown architecture`. Both arches fail the
same way.

A later upstream run (thp branch, 41264409523, image 20261026.0455.2) linked fine with the same
code: the image change hides or fixes the mismatch, but the build still depends on whatever CLT
SDK the image carries.

## Fix

`cmake/corrosion_macos_sdk.cmake`, included right after `add_subdirectory(extern/aurora)`, removes
`/Library/Developer/CommandLineTools/SDKs/*` from `INTERFACE_LINK_DIRECTORIES` of `nod-static` and
`nod-shared` (Corrosion's imported targets for nod). The `-isysroot` SDK (Xcode's) then supplies the
system libraries. No-op on other platforms (the property is only set for macOS targets).

## Check

`tools/corrosion_clt_test.sh`: configures a one-file crate with Corrosion v0.6.1 for
`aarch64-apple-darwin` (works on Linux, configure only) and a shared library that links it, then
reads its link line from build.ninja.

Before (fix off, `PB_APPLY_FIX=OFF`, same as main's code), fails:

```
FAIL: link line has the Command Line Tools SDK:
  LINK_LIBRARIES = -Wl,-rpath,/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib  libnod.a  -lSystem  -lc  -lm
```

After (fix on): `ok: probe links nod without the Command Line Tools SDK`. Both checked with
Corrosion fetched from GitHub (v0.6.1) and with a local v0.6 checkout.

Corrosion also sets `LIBRARY_PATH` to the CLT SDK for cargo, but only when the host macOS is older
than 13 (Darwin < 22); the CI image is macOS 26, so that path is not taken and is left alone.

Not in the gate: it fetches Corrosion from the network each run.

## Tried

- Pushing task/B1 early to see the fork's Build workflow run on macOS runners: the runner's git
  fence forbids `git push` in a task (only `done` pushes).

- First `tools/check.sh` failed at configure: `0011-gfx-negative-viewport.patch doesn't apply`. The
  slot's extern/aurora working tree held older versions of patches 0011/0016/0017 (files from
  2026-10-28). Every current patch applied cleanly on a fresh aurora worktree at the pinned commit. I
  copied its 4 differing files (lib/gfx/common.cpp, lib/rmlui.cpp, lib/webgpu/gpu.{cpp,hpp}) over
  the slot's, and the second gate run passed. Nothing to do with B1, and nothing was committed.

## Not verified

- A real macOS link of libdol.dylib: no macOS SDK or Xcode on this machine, and the CI that failed is
  upstream's (mariopartyrd, no write access to re-run it). The fork's Build workflow has never run.
  Upstream main stays red until its next push; it can only go green from a push there.
