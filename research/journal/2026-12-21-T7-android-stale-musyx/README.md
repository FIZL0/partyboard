# T7: Android build after a stale musyx checkout

Purpose: run the check T6 skipped (T6 journal: research/journal/2026-12-21-T6-musyx-recorded-commit/README.md). The Android build ran after extern/musyx was left on another commit. T6 made cmake/musyx_patches.cmake check out the superproject's recorded musyx commit at configure.

Setup:
- Slot s2's musyx object store lacked 15e2d06d (N153's musyx), so it was fetched from slot s1's submodule git dir with `git fetch <s1 modules/extern/musyx> 15e2d06dd0cd...`.
- Reverse-applied 0001-snd3d-no-listener-pan, checked out 15e2d06d ("Fix debugger header inclusion"), and applied the patch there again. This left a patched tree on the wrong commit, as the slot had.
- The slot's extern/aurora was also on a stale commit (514339438) and dirty.

Run:
- `ANDROID_HOME=~/Android/Sdk ANDROID_NDK_VERSION=29.0.14206865 cmake --preset android-arm64`
- `cmake --build --preset android-arm64` in a fresh build/android-arm64.

Result:
- Configure printed "extern/musyx: at 15e2d06d…, the superproject records dc56c921…: checking it out" and "extern/musyx: applied …/0001-snd3d-no-listener-pan.patch". aurora likewise went back to 51797212 and its patches applied.
- `git submodule status` afterward: musyx at dc56c921 with no `+`.
- Build: exit 0, 1423 steps. synth.c compiled with no `musyxDebuggerIsPaused` error. libdol.so, libmain.so and all overlay .so files linked.
- No code change was needed.

Not verified: the APK (Gradle) and running on a device or emulator. That is out of scope; the failure was a compile error, which the CMake build covers.
