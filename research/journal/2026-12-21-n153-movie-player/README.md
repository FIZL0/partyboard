# N153: movie player from upstream

Upstream's movie player (THP playback with audio) is on task/N153. Movies play on desktop, in the browser and on the
Android x86_64 emulator. While netplay is active, the movie clock moves one game frame per frame, so every peer decodes
the same frames. A match start closes a movie that is still playing.

## What was done

- Cherry-picked upstream mariopartyrd/partyboard's `thp` branch with `-x`:
  - 88bef184 "Movie player support": THP playback with audio. Adds `src/game/THPSimple.c`, `thpmain.c` and `THPDraw.c`
    to `files.cmake`, links `aurora::thp`, adds `partyboard_audio_output_get` in `src/port/audio.cpp`, byteswaps the THP
    headers, drops the HuTHP stubs and some OS/DC stubs from `stubs.c`, and no longer #ifdefs out the bootDll intro and
    the modeseldll movies. The `src/msm/msmstream.c` struct declaration change comes with this commit, as upstream wrote it.
  - a8373a5d: Android compile fix.
  - e8b23589: modeseldll include. Not in the brief's three; modeseldll does not compile without it (thpmain.h include).
  - 3542fb5a and 0f6c931e: MusyX bump dc56c921 -> 15e2d06d. 0f6c931e is the second half: it has the submodule commit the
    thp branch ends on (15e2d06d), plus `MUSYX_ENABLE_DEBUGGER` OFF and PIC for the musyx target. Not in the brief's three
    either.
- Conflicts:
  - `CMakeLists.txt`: kept our pbnet and MinGW lines, added `aurora::thp`, kept `include(cmake/musyx_patches.cmake)`
    before the debugger option.
  - `src/port/audio.cpp`: kept our atomic master volume and `set_master_volume`, added `sCurrentOutput`.
- Not taken: de89693f (SDL Java update for Android). It is not in the brief.
- Our own commit ce1f351c, "N153: movie clock frame-locked while netplay_active; match start closes a playing movie":
  - `thpmain.c` THPClockNow/THPClockTick. Upstream paces decoding by the wall clock (OSGetNativeTime). While
    `netplay_active()` is true (every `--script` run, and matches), the clock moves one 60 Hz game frame per
    THPTestProc frame. Offline keeps the wall clock.
  - `thpmain.c` HuTHPNetplayKill, called from MatchStartProc (`src/port/netplay_match.c`, logs
    "netplay: match start: closed the playing movie"). THPProc is a dol root process, so the match start's menu process
    kill (HuPrcKillIf overlay_process) never ends it. Without this, a movie playing at match start would decode on into
    the board and free its sprite after HuSprClose. HuTHPNetplayKill tears the movie down the way THPTestProc's own exit
    does: sprite, audio stop, load stop, close, buffer free, then THPSimpleQuit restores the AI DMA callback.
- Our own commit 05a25aea, "N153: movie clock: a jump back (netplay_active changed mid-movie) resyncs like a long pause instead of stalling":
  - `thpmain.c` THPTestProc's PC loop now resets elapsed when the clock delta is negative, as it already did for a gap over
    250 ms. When `netplay_active()` switches on during a movie, THPClockNow goes from the wall clock to THPClock, which
    starts at 0. Without this reset the delta was huge and negative, and decoding stopped. The spec review found it.
  - The scripted intro's `--turbo` hash log is identical before and after this commit (5600 frames).

## Findings

- The THP audio ring gates decoding. THPSimpleDecode waits for a free audio slot, and the mix callback frees it. With the
  THP mix muted (temporary `PB_THP_MUTE` test switch), the movie stalled and the hash log differed from frame 5424. So
  the movie's timing depends on its sound being mixed. In netplay, the frame-locked MusyX does that mix on the game
  thread. THP disc reads are synchronous (aurora's DVD has no worker thread), and the movie's sound is consumed by the
  frame-locked MusyX cycles, so decoding is deterministic there.
- MusyX bump: `cmake/patches/musyx/0001-snd3d-no-listener-pan.patch` still applies to 15e2d06d (`git apply --check`,
  and configure applied it). Every sndPC*/SND_PC_* name the port uses (sndPCConfigure, sndPCGetRenderInfo, sndPCRender,
  sndPCSetOutputCallback, sndPCSetSynchronization, SND_PC_CONFIG, SND_PC_RENDER_INFO) is still in the new headers.
- N122 frame-locked MusyX check: `party_check.sh` (two `party.script --match 0@1500 --turbo` runs) is identical over
  135000 frames. The match is over at frame 96948, the same frame N122 recorded.
- Web function_module ranges (the N97/N99 concern): every browser match start (`run_web.sh`'s tab and both `web_pair`
  tabs) logged "killed 1 menu processes". So `web_rel_function_owner` still tells bootDll's processes apart with the
  movie code in the dol. The movie's own process is not an overlay process there either, and HuTHPNetplayKill ended it.

## Checks

All run on this machine, with `PB_DISC`.

- Desktop intro, scripted (`--script` with no presses, end 5600), normal speed: the intro movie decoded all 2390 frames.
  Frame captures at movie frames 30, 300, 900 and 1700 (2048x1536): frame 30 mean RGB 5,2,24. The others have mean RGB
  116-145 with stddev 61-84. Each differs strongly from the previous one.
- The same script with `--turbo`: hash log identical to the normal-speed run (5600 frames).
- Audio: SDL disk driver capture of the normal-speed run is silent for the first 10 s, then RMS 2000-8000 per second
  through the movie. The same run with the THP mix muted was silent all through the movie, so the sound is the movie's
  own.
- Mode select movies: `party.script` to frame 1600 played `opmov_s00` (mode select entry). The `--match 0@1500` start
  closed it at movie frame 58 ("killed 2 menu processes", as N67 recorded for modeseldll).
  The same script to frame 3200 without `--match`: all three movies played. The intro was skipped by party.script's A at
  frame 120, after 41 movie frames, as the game does. `opmov_s00` ran 112 frames. `opmov_c00` played after a mode was
  picked: frame 30 mean RGB 132,143,137, stddev 59-78.
- skipBootSequence: bootDll goes to modeseldll with no movie opened.
- Desktop two-peer (N148 harness, own user dirs, iroh, no skipBootSequence): both copies were in the intro movie when
  the host started. Both logged "killed 1 menu processes" and "closed the playing movie". Session 1 hash logs are
  identical for 13076 frames (turn 1, a minigame, into turn 2). No desync.
- Desktop + browser (N148 `run_web.sh`, `WEB_FAST=1 tools/web.sh` build): PASS. The tab also logged "killed 1 menu
  processes" and "closed the playing movie". Session 1 hash logs are identical for 13271 frames (turn 2, 2 minigames).
  The tab's screenshot taken during the intro has nearly the same colour statistics as desktop movie frame 300
  (mean 126,139,144 vs 125,138,144), so the movie draws in the browser.
  The N148 pair harness edits (apply.py) were in this first browser build; the web_pair build had none.
- Two browser tabs (`tools/web_pair.mjs`, a fresh `WEB_FAST=1 tools/web.sh` build of the committed tree, `WEB_PORT=8853`,
  `PAIR_ARGS="--hash-log /tmp/h.log"`): PASS. Both tabs were in the intro movie at the match start (both logged the movie
  opening at 20.8 s and the start at 37.4 s). Both logged "killed 1 menu processes" and "closed the playing movie". Session
  1 hash logs are identical for 12160 frames (turn 2, 1 minigame). No desync lines.
- Android x86_64 emulator (hst34): the log shows the intro movie opening (its buffer size line). Screenshots 10 s apart
  all differ strongly from each other. To get there:
  - (a) The android-x86_64 preset did not configure with N152's Dawn ("When cross-compiling, you must specify a host
    protoc"). Configured it with `-DDAWN_BUILD_PROTOBUF=OFF -DTINT_BUILD_IR_BINARY=OFF`.
  - (b) Every APK has crashed at launch since N152: UnsatisfiedLinkError for
    `org.libsdl.app.SDLSurface.auroraNativeSetSurfaceReady`. Aurora 51797212 renamed it to
    `dev.encounter.aurora.AuroraSurface.nativeSetSurfaceReady`. A temporary C forwarder (not committed) made it boot.
  - Both are filed as B2 (critical).
- Frame captures failed at first: a plain offline run (no `--script`) wrote no PNGs, and `--turbo` skips presents, so the
  captures are lost. `--script` at normal speed works (as in N152's shots_run.sh).
- tools/check.sh: run by `agent-runner done`.

## Merge gate failure (rerun)

The first attempt's merge gate failed with `fatal: Unable to checkout '15e2d06dd0cde2ff0e22012d4e40b281b75a4c8c' in submodule path 'extern/musyx'`.

Cause: in the merge worktree, extern/musyx was still at main's dc56c921, with `cmake/patches/musyx/0001-snd3d-no-listener-pan.patch` applied (snd3d.c modified). The gate's step `git submodule update --init --quiet extern/musyx` refuses to overwrite local changes ("Your local changes to the following files would be overwritten by checkout: src/musyx/runtime/snd3d.c"). The commit itself is on AxioDL/musyx main, so it was not a missing commit.

Reproduced in the slot: I checked musyx out at dc56c921 with snd3d.c modified and ran the gate's line, which gave the same error. With `--force` added, the update succeeds and extern/musyx is at 15e2d06 with a clean tree. Configure (cmake/musyx_patches.cmake) applies the patch again.

Fix: tools/check.sh now uses `git submodule update --init --force --quiet extern/musyx`.

The rerun moved the earlier commits onto current main by cherry-pick. Main had B3's Android JNI forwarder and T6's musyx checkout in configure by then. The old done commit's plan/TODO.md and plan/DONE.md edits were dropped, since they re-added the stale B2 task.

After the rebase the gate's match_test link failed: MatchStartProc now calls HuTHPNetplayKill, which the test's stub
file lacked. tools/netplay/match_test.c stubs it (returns 0, no movie). tools/check.sh then passed.

Rerun check on the rebased tree: the desktop intro script (harness/run_intro.sh, no shot hook, end 5600) ran all 5600
frames. The SDL disk driver capture was silent for the first 10 s, then RMS 1700-5700 per 10 s through the movie, as
the first attempt saw.

## Not verified

- Android audio (the emulator runs with `-audio none`), arm64 device, iOS (no device), Windows (not built here).
- Browser audio of the movie (no audio probe run).
- A guest idle in mode select long enough for a demo when the host starts. That is a peer pair where one peer sits in
  mode select's movie when the host starts. All pair runs had both peers in the intro. The scripted `--match 0@1500` run
  covered closing mode select's movie on one copy.
- Mode select movie frame captures in the browser and on Android. Only the intro was looked at there.
- Offline wall-clock pacing by eye or ear on a visible window (hidden window only).
- Offline: a movie whose process is killed from outside without HuTHPNetplayKill (only the match start calls it).
- Most in-game checks above (frame captures, two-peer, web, Android) were run on the first attempt's tree, before the
  rebase onto main. The rerun re-ran tools/check.sh and the desktop intro audio run only. The rebase brought in B3 and
  T6, which touch Android startup and configure, not the movie code.

## Harness

Files in `harness/`:

- `run_intro.sh <name> <script> [args]`: scripted run with PB_THP_SHOT shots, disk audio and a hash log, in
  `.n153-runs/<name>/`. Copied from `.n153-runs/run_intro.sh`, with a comment on the temporary PB_THP_SHOT hook.
- `intro.script`: sits through bootDll's intro movie with no presses, to the title screen (end 5600). Copied from
  `.n153-runs/intro.script`.

The two-peer runs used `research/journal/2026-10-29-n148-start-unready/harness` (apply.py, run.sh, run_web.sh), with
split.py from the N38 journal and tools/netplay/hashdiff.py. RMS: `research/journal/2026-10-28-n112-audio/harness/rms.py`.
