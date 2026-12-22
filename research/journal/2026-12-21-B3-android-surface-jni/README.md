# B3: Android closes at launch since N152's aurora bump

Every APK since N152 closes as soon as its surface is created. aurora 51797212 renamed its JNI entry to
`Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady`, for aurora's own `AuroraSurface` Java class. Our SDL Java
shim (`platforms/android/app/src/main/java/org/libsdl/app/SDLSurface.java`, N36) still declares
`auroraNativeSetSurfaceReady` on `org.libsdl.app.SDLSurface`. Nothing exports that name any more.

## Why N152's check missed it

N152 only built Android: the `android-arm64` CMake preset with NDK 29 (see its journal, "Android and iOS on a device ...:
only built"). It never installed or launched an APK. A missing JNI symbol links fine, because Java resolves `native` methods
when they are first called, not at link time. Only a launch shows the problem. The configure failure (below) did not
show either, because N152 reused a build dir that was already configured.

## Before (main, 47c85bd7)

- Fresh configure: `cmake --preset android-x86_64 -B <fresh dir>` (NDK 29.0.14206865) stops with:
  `CMake Error at .../dawn-src/third_party/protobuf.cmake:190: When cross-compiling, you must specify a host protoc via
  -DPROTOC_EXECUTABLE=... or provide a CMAKE_CROSSCOMPILING_EMULATOR.` / `Configuring incomplete, errors occurred!`
- APK built from main's code (N153's already-configured build dir, so the configure error did not apply). Its
  `libdol.so` exports only `Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady` (llvm-nm -D). It was installed
  on hst34 (x86_64 AVD, `-gpu host -feature Vulkan`, DISPLAY from a private headless gamescope) and launched with monkey.
  logcat:
  ```
  E AndroidRuntime: FATAL EXCEPTION: SDLActivity
  E AndroidRuntime: java.lang.UnsatisfiedLinkError: No implementation found for void org.libsdl.app.SDLSurface.auroraNativeSetSurfaceReady(boolean) (tried Java_org_libsdl_app_SDLSurface_auroraNativeSetSurfaceReady and ..._Z) - is the library loaded, e.g. System.loadLibrary?
  E AndroidRuntime: 	at org.libsdl.app.SDLSurface.surfaceCreated(SDLSurface.java:105)
  ```

## Fix

- `src/port/android_surface.c` (added to `dol` only when building for Android, in CMakeLists.txt) exports the old name and
  forwards it to aurora's export. We kept the C forwarder instead of moving the shim to aurora's `AuroraSurface`. Using
  `AuroraSurface` would also mean changing how SDLActivity creates its surface (`createSDLSurface`) and adding aurora's
  Java source to Gradle. That is more Java to keep in step with each SDL Java sync.
- `CMakePresets.json` `android-base`: `DAWN_BUILD_PROTOBUF=OFF`, `TINT_BUILD_IR_BINARY=OFF`. These are the values N153
  used by hand. They apply to both Android presets.
- `platforms/android/scripts/sync-sdl-java.sh` (the task brief says `tools/sync-sdl-java.sh`, but the script lives here):
  besides the shim warning it already printed, it now warns when aurora's `window.cpp` no longer has the
  `AuroraSurface` JNI name, or when the forwarder is missing.

## After

- Fresh build dir (we moved N153's `build/android-x86_64` aside and later deleted it):
  `./gradlew :app:assembleDebug -Ppartyboard.nativeAbis=x86_64` configures (no protoc error) and builds.
  `libdol.so` now exports both names.
- The fixed APK was installed on hst34 and launched. logcat has 0 `UnsatisfiedLinkError` / `FATAL EXCEPTION` lines
  after 40 s, and the process is still alive. The pulled `files/logs/partyboard.log` reaches
  `objdll>Link DLL:bootDll.so` / `bootDll.so prolog start`. The screen capture shows the Hudson logo with the
  "No controller assigned" notice.

## Snag on the way

The slot worktree's `extern/musyx` was still on N153's commit 15e2d06d, not main's recorded dc56c921. The first fixed build
failed in synth.c (`musyxDebuggerIsPaused` undeclared). We fixed the checkout by reversing the configure-applied patch
0001, checking out dc56c921 and configuring again, which re-applies the patch. Configure checks out the recorded commit
for aurora (N152) but not for musyx. Another task that reuses a slot could hit the same thing (filed as T6).
The slot's Linux build dir had the same kind of leftover: `MUSYX_ENABLE_DEBUGGER=OFF` in its cache, while a fresh
configure defaults to ON. As a result, `tools/check.sh` failed to link libdol.so (`undefined reference to
musyxDebuggerSetPaused`). We configured it again with `-DMUSYX_ENABLE_DEBUGGER=ON`, and after that the gate passed. This
was a state problem in the slot, not a problem in this diff.

## Not verified

- arm64 APK on a real phone: no Android phone here. The forwarder is the same C code for every ABI.
- The gamescope that hosted the emulator's display keeps running until its own `sleep 3500` ends. The emulator was
  stopped with `adb emu kill`.
