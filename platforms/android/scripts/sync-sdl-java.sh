#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../../.." && pwd)"
SRC_DEFAULT="$ROOT_DIR/build/android-arm64/_deps/sdl-src/android-project/app/src/main/java/org/libsdl/app"
SRC_DIR="${1:-$SRC_DEFAULT}"
DST_DIR="$ROOT_DIR/platforms/android/app/src/main/java/org/libsdl/app"

if [[ ! -d "$SRC_DIR" ]]; then
  echo "SDL Java source directory not found: $SRC_DIR" >&2
  exit 1
fi

mkdir -p "$DST_DIR"
cp -f "$SRC_DIR"/*.java "$DST_DIR"/
echo "Synced SDL Java sources from $SRC_DIR to $DST_DIR"

# Upstream SDLSurface.java lacks aurora's surface-ready calls; without them aurora never draws (black screen).
if ! grep -q auroraNativeSetSurfaceReady "$DST_DIR/SDLSurface.java"; then
  echo "warning: re-add auroraNativeSetSurfaceReady to SDLSurface.java (declaration; false in surfaceCreated and" >&2
  echo "  surfaceDestroyed, true after 'mIsSurfaceReady = true' in surfaceChanged), see git log -S auroraNativeSetSurfaceReady" >&2
fi

# B3: aurora (since 51797212) exports Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady; the shim's
# auroraNativeSetSurfaceReady reaches it only through src/port/android_surface.c. If aurora renames it again, the
# forwarder fails to link (NDK's --no-undefined), and without the forwarder the app dies at launch with
# UnsatisfiedLinkError: check both names.
AURORA_JNI=Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady
if ! grep -q "$AURORA_JNI" "$ROOT_DIR/extern/aurora/lib/window.cpp"; then
  echo "warning: aurora no longer exports $AURORA_JNI; update src/port/android_surface.c to its new name" >&2
fi
if ! grep -q "Java_org_libsdl_app_SDLSurface_auroraNativeSetSurfaceReady" "$ROOT_DIR/src/port/android_surface.c"; then
  echo "warning: src/port/android_surface.c lost the SDLSurface.auroraNativeSetSurfaceReady forwarder" >&2
fi
