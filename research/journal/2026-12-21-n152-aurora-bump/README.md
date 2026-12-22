# N152: aurora bump to 51797212 (BLOCKED, not landed)

BLOCKED. The aurora bump builds and keeps netplay runs deterministic, but once a memory card opens the new build
crashes in mode select (SIGSEGV in libvulkan_radeon, then a heap corruption once the card is open). party.script
also still differs from the old build by one frame at 80670 (the GWSystem flag (1,28)).
Nothing here is on main; the branch task/N152 is the only home for it.

## What was done

- `extern/aurora` 514339438 -> 51797212 (upstream mariopartyrd/partyboard 3533cb74's bump).
- `src/port/stubs.c`: the GXGetYScaleFactor stub is removed (aurora has it now).
- Cherry-picked upstream ff786158 (keyboard/mouse to RmlUi through an aurora::input layer: `src/port/ui/input.cpp`
  and `.hpp`, `ui.cpp` register/unregister) and cccbf87e (`AuroraSetDrawsBlocking(true)` in `src/port/portmain.cpp`).
  148b46d2 is skipped, as the brief says.
- `cmake/patches/aurora`: dropped 0002 (depth copy formats), 0006 (OSTime DST), 0013 (surface sync unlocked): upstream
  has them. The rest were rebased by hand onto the split of `gfx/common.cpp` into `gfx/frame.cpp`, `recording.cpp`,
  `encoding.cpp` and others: 0003, 0004, 0005, 0007, 0010, 0011-gfx-negative-viewport, 0011-turbo-present-skip, 0012,
  0014-gfx-frame-capture-ui, 0014-present-safe-insets, 0015, 0016, 0017. 0001 and 0009 apply as they were. Hunks are
  placed so no patch's context touches another's.
- New patches:
  - 0018-web-gx-immediates-uniform: aurora's GX draws now pass 64 bytes of per-draw data as WebGPU immediates. The
    emdawnwebgpu in `~/emsdk` has no SetImmediates (headless Chromium 159 has GPURenderPassEncoder.setImmediates).
    Under `__EMSCRIPTEN__` the data goes to the uniform buffer, bound as group 3; the WGSL `var<immediate>` becomes
    `var<uniform>`.
  - 0019-dvd-reads-on-the-caller: aurora's new DVD worker thread is never started, so every DVDReadAsync completes
    before it returns, as before.
  - 0020-vec-square-mag-no-fma: PSVECSquareMag sums as before aurora f8573d3 instead of two fmaf.
  - 0021-card-region-from-disc: the card region and path come from the disc's ID when CARDInit's game name is not
    4 chars (ours is "Party Board").
- Check: all 18 patches apply on a clean 51797212, and each reverse-checks alone on the fully patched tree.
  The desktop `linux-default-relwithdebinfo` build succeeds.

## Findings

- Baseline: old build (main at 70d6ff0a), `tools/netplay/party_check.sh` (party.script, `--match 0@1500`, `--turbo`,
  135000 frames): two runs identical, "match over at frame 96948".
- New build before 0019: the board started 3 frames later (state of frame 1504 reached at 1507), and two new runs
  differed from each other at frame 88666 (match over 98748 vs 99868). Cause: aurora's DVD worker thread (aurora
  b59a3a5). A load finished on a frame that depended on thread timing. With 0019: the new runs are identical to each
  other and end at 96948, like the old build.
- Remaining difference new vs old (deterministic, same in every new run): hashdiff first differs at frame 80670, only
  in the sys section (GWSystem). Flag (1,28) is set at 80670 instead of 80671. Flag (1,21) and bytes 7-8 are one frame
  early around 80692-80716. They are equal again until 102530 (after the match ended); GWSystem bytes 2-3 differ from there.
- gdb line breakpoints in both builds: `src/game/board/star.c` ExecStar -> BoardStarGive. Its wait
  `while (msmStreamGetStatus(...) != 0)` (star.c:638) lasts 115 frames on the new build, 116 on the old. The star-get
  stream's reads, read callbacks and msmStreamActivateStream happen on the same frames with the same locked audio frame
  count (`src/port/audio.cpp` sLockedFrames) in both builds. But MusyX's first stream update callback
  (msmStreamUpdateFunc, len1=630) comes at frame 80447 on the new build vs 80448 on the old, so the stream ends a frame
  sooner.
- Board-load frame capture (`harness/shots_run.sh`: PB_LIFECYCLE_TEST shot every 2 loops, 1480-1700, no turbo, vsync
  off, fresh user dir): no black frames on either build (`blackframes.py`: no frame with >98% pixels under 8). The old
  build dips to mean 113 at 1512-1514 inside the white wipe; the new build does not dip. The new build sat on the
  memory-card prompt ("continue without saving") before the match. No card had opened and no MemoryCardA.USA.raw was
  created. Cause: since aurora a4397b9 the card region comes from CARDInit's game name, which must be a 4-char disc ID.
  That is 0021.
- With 0021 the card opens (MemoryCardA.USA.raw is created, with the same "Failed to open file: MARIPA4BOX0" lines as
  the old build on a fresh card). But the game crashes in mode select (overlay 74) right after the card loads, 3 of 3
  runs: SIGSEGV in a libc memcpy inside libvulkan_radeon, from `dawn::native::vulkan::CommandBuffer::RecordRenderPass`,
  in the queue submit of aurora's end_frame present callback (aurora.cpp:494) on aurora's render worker thread.
  Dawn validation on (skip_validation and disable_robustness commented out) reports no WebGPU error. Under gdb it does
  not crash (timing).
- Experiment: desktop draws switched to 0018's uniform path instead of immediates. The game then passes mode select,
  and aborts with glibc "free(): invalid size" at the match start (OvlKill -> HuPrcCall). So heap corruption happens
  somewhere once a card is open. The party runs never hit this, because before 0021 no card opened.
- gdb tips: `'netplay.c'::frame` gives the netplay frame; `'(anonymous namespace)::sLockedFrames'` gives the locked
  audio frame. A hardware watch on `-l GWSystem.flag[1][3]` is cheap; a conditional breakpoint on _SetFlag is too slow
  (the camera sets flag (1,21) every frame).

## What failed / ruled out

For the one-frame difference:
- nod v2.0.0-alpha.12 vs alpha.10 (built against alpha.10's package via `-DAURORA_NOD_PACKAGE_URL`): same difference.
  aurora's cmake migrates AURORA_NOD_VERSION alpha.10 to alpha.12 by itself.
- PSVECSquareMag: 0020 changed nothing here; it is kept anyway because game logic calls it.
- frsqrte's new unsigned form (same bits).
- AR.cpp: only a stray semicolon.
- DVDReadPrio / readFromHandle / DVDFastOpen semantics: same results.
- MusyX object files are identical between the builds (objdump). msm and audio.cpp objects differ only by the larger
  DVDFileInfo (aurora added auroraHandle) in stack frames.

For the crash:
- Card name copies are bounded (4 and 2 bytes); CARDMount ignores the work area; CARDRead and fileRead are bounded.
- glibc malloc checking (`LD_PRELOAD=/usr/lib/libc_malloc_debug.so.0`, `GLIBC_TUNABLES=glibc.malloc.check=3`) made
  the game so slow that a 240 s run only reached overlay 1: inconclusive. Give it a much longer timeout.

## Not verified

All because the new build crashes once a memory card opens, so no landable state was reached:
- two-peer desktop pair runs and web_pair runs;
- web build and a web party.script hash log;
- keyboard driving the prelaunch menu and the online lobby (ff786158), and touch;
- Android, Windows (MinGW) and web builds;
- tools/check.sh.

## Next steps

1. Find the heap corruption with a card open:
   - glibc malloc checking (`LD_PRELOAD=libc_malloc_debug.so.0`, `GLIBC_TUNABLES=glibc.malloc.check=3`);
   - valgrind on a short run to mode select;
   - a Linux ASan build (CMakeLists.txt's USE_ASAN is Windows-only, "doesn't work on Linux yet").
   - Compare upstream partyboard 3533cb74 + 148b46d2, which opens a card on this aurora.
2. The stream: find out why MusyX starts the star-get stream voice a frame sooner. Compare the stream slot and voice
   setup (sndStreamActivate, the first ARAM update) between the builds. Check whether the larger DVDFileInfo shifts
   any msm StreamInfo or slot field that is read by a fixed offset.

## Harness

Files in `harness/`. Both builds are the desktop `linux-default-relwithdebinfo` preset. The old build is a worktree
of main 70d6ff0a built with the same preset, at the scratch path `/home/ryha/.cache/claude-tmp/claude-1000/s/943097929546/scratchpad/old`.

- `shots_run.sh <name> <repo dir>`: board-load game frames every 2 loops from 1480 to 1700 (PB_LIFECYCLE_TEST shot
  steps), in `.n152-runs/shots/<name>/png`. Output: `out.txt`, exit line on stdout. Copied from `.n152-runs/shots/run.sh`.
- `blackframes.py <folder>...`: prints each folder's frame count, black-frame count (>98% pixels under 8), and a
  brightness list. Run it on the `png` folders from `shots_run.sh`. It needs PIL. Copied from the scratchpad.
- `gdb_pair_run.sh`: runs party.script under gdb on the old and new builds at once (`--turbo`, 900 s timeout), logging
  the flag (1,28)/(1,21) writes into `.n152-runs/flag/{old,new}/out.txt`. It calls `$S/flag.gdb`, so copy
  `stream_trace.gdb` or the gdb script as `flag.gdb` beside it. Copied from `.n152-runs/flag/run.sh`.
- `stream_trace.gdb`: gdb script for the star-get stream at frames 80440-80452. It logs the audio read, the msm read
  callbacks, msmStreamActivateStream, msmStreamUpdateFunc and msmSysRegularProc, with the netplay and locked audio
  frames. Copied from `.n152-runs/flag/flag.gdb`. Run it with `gdb -q -batch -x stream_trace.gdb --args ./partyboard
  --script <repo>/tools/netplay/party.script --match 0@1500 --turbo`.
