# T8: N153's movie player checks, run again on the rebased tree

main at 681744a9 (contains N153's merge 764cf6da). N153 ran these on its first attempt's tree, before the rebase. No product code changed; only this journal and the harness copy.

## Checks

All run on this machine with PB_DISC set. All PASS.

1. Desktop frame captures. build/linux-default-relwithdebinfo with a temporary shot hook (T8Shot in src/game/thpmain.c, after both THPSimpleDrawCurrentFrame calls, captures frames 30, 300, 900, 1700 via aurora_capture_frame). Hook removed with git restore, not committed. harness/run_intro.sh with N153's intro.script (no presses, end 5600). All 5600 frames ran; 4 captures at 2048x1536:
   - 30: mean RGB 5,1,24 (dark, as N153's 5,2,24)
   - 300: 124,137,143, sd 72
   - 900: 115,120,132, sd 68
   - 1700: 144,129,137, sd 79
   - N153 had means 116-145, sd 61-84
   - Neighbours differ: RMSE 0.29 (300 vs 900), 0.39 (900 vs 1700)
   - Frame 900 by eye: a movie frame (castle tower)
2. Two browser tabs. `WEB_FAST=1 tools/web.sh` on the clean tree, then `WEB_PORT=8853 PAIR_ARGS="--hash-log /tmp/h.log" DUMP_FILES=/tmp/h.log node tools/web_pair.mjs $PB_DISC build/t8-webpair 420`.
   - Both opened the intro movie ("Size 1352c0" at 13.2 s and 14.4 s). Match started at 31.0 s.
   - Both logged "killed 1 menu processes" and "closed the playing movie".
   - Reached turn 3, 3 minigames, 0 desync lines.
   - Session 1 hash logs (N38 split.py) identical for 25625 frames.
3. Desktop two-peer. N148 harness (research/journal/2026-10-29-n148-start-unready/harness): apply.py, then `run.sh t8pair 300`. The apply.py edits to netplay.c and online.cpp were removed with git restore; desktop rebuilt clean. Own user dirs, iroh.
   - Both logged "Size 1352c0", "killed 1 menu processes", "closed the playing movie".
   - Session 1 hash logs identical for 17761 frames (turn 1, a minigame, into turn 2). 0 desync lines.
4. Android x86_64 emulator (AVD hst34, `-no-window -audio none -gpu host -feature Vulkan`, DISPLAY from a private headless gamescope). APK: `./gradlew :app:assembleDebug -Ppartyboard.nativeAbis=x86_64`, JDK 21, NDK 29.0.14206865. No extra flags needed. N153 needed -DDAWN_BUILD_PROTOBUF=OFF and a JNI forwarder; B3 and the musyx fixes on main cover that.
   - Booted; log shows the intro movie opening ("Size 1352c0").
   - 6 screenshots 10 s apart all differ (RMSE 0.21-0.49).
   - One, by eye, shows a movie frame with the "No controller assigned" notice over it (expected, no pad).

## Result

The rebase changed nothing these checks see. The numbers match N153's first-attempt runs.

## Not verified

Still open, as in N153: Android audio (the emulator runs with -audio none), arm64 device, iOS, Windows, browser movie audio, a peer idle in mode select's movie at match start, mode select movie captures on browser and Android, and offline pacing by eye on a visible window.

Browser frame captures: web_pair's title-time tab screenshots (taken during the intro, before the 31 s start) have mean RGB 127,138,143 and 126,138,144, sd 74, close to desktop movie frame 300 (124,137,143), as N153 found. No per-frame browser captures.

## Harness

- harness/run_intro.sh: N153's script, with run dirs in .n153-t8-runs/ (gitignored) and the repo root taken from the script's place.
- harness/intro.script: N153's intro script (copy).
- harness/shot_hook.diff: the temporary T8Shot hook (`git apply`, rebuild, `git restore src/game/thpmain.c` after). Not in the product code.
