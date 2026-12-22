# N152: aurora bump to 51797212

The bump lands. The crash once a memory card opened was a stack overflow in the game's process stacks. Process
stacks are now at least 256 KB. The one-frame party.script difference at 80670 came from the earlier build having
no memory card (before 0021), and it is gone. The work is on the task branch task/N152.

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
- Remaining difference new vs old (deterministic, same in every new run; explained below: the no-card run had it,
  and with a card open the hash logs are identical): hashdiff first differs at frame 80670, only
  in the sys section (GWSystem). Flag (1,28) is set at 80670 instead of 80671. Flag (1,21) and bytes 7-8 are one frame
  early around 80692-80716. They are equal again until 102530 (after the match ended); GWSystem bytes 2-3 differ from there.
- gdb line breakpoints in both builds (explained below: the no-card run only): `src/game/board/star.c` ExecStar -> BoardStarGive. Its wait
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
  not crash (timing). (Explained below: a stack overflow, not a Vulkan bug.)
- Experiment: desktop draws switched to 0018's uniform path instead of immediates. The game then passes mode select,
  and aborts with glibc "free(): invalid size" at the match start (OvlKill -> HuPrcCall). So heap corruption happens
  somewhere once a card is open. The party runs never hit this, because before 0021 no card opened. (Explained
  below: the overflow ran into the malloc heap.)
- gdb tips: `'netplay.c'::frame` gives the netplay frame; `'(anonymous namespace)::sLockedFrames'` gives the locked
  audio frame. A hardware watch on `-l GWSystem.flag[1][3]` is cheap; a conditional breakpoint on _SetFlag is too slow
  (the camera sets flag (1,21) every frame).

## What failed / ruled out

For the one-frame difference (explained below: the no-card run only):
- nod v2.0.0-alpha.12 vs alpha.10 (built against alpha.10's package via `-DAURORA_NOD_PACKAGE_URL`): same difference.
  aurora's cmake migrates AURORA_NOD_VERSION alpha.10 to alpha.12 by itself.
- PSVECSquareMag: 0020 changed nothing here; it is kept anyway because game logic calls it.
- frsqrte's new unsigned form (same bits).
- AR.cpp: only a stray semicolon.
- DVDReadPrio / readFromHandle / DVDFastOpen semantics: same results.
- MusyX object files are identical between the builds (objdump). msm and audio.cpp objects differ only by the larger
  DVDFileInfo (aurora added auroraHandle) in stack frames.

For the crash (explained below: a stack overflow in the process stacks):
- Card name copies are bounded (4 and 2 bytes); CARDMount ignores the work area; CARDRead and fileRead are bounded.
- glibc malloc checking (`LD_PRELOAD=/usr/lib/libc_malloc_debug.so.0`, `GLIBC_TUNABLES=glibc.malloc.check=3`) made
  the game so slow that a 240 s run only reached overlay 1: inconclusive. Give it a much longer timeout.

## Second session (gate repair and the blockers)

Gate repair:
- The merge gate failed with "ninja: error: rebuilding 'build.ninja'". A checkout whose extern/aurora still held the
  old commit, with the old patches applied, got the new patches applied onto old code. Git leaves a dirty submodule
  where it is.
- `cmake/aurora_patches.cmake` now checks out the commit the superproject records first, and deletes the files the
  patches create, when extern/aurora is on another commit.
- The runner's repair sessions wrote this fix (commit c62b2e72 on the merge). It never reached the task branch. It is
  taken over unchanged.

The crash:
- Aurora 51797212's card code keeps big block buffers on the stack. Frame sizes from objdump of libdol.so:
  CardRawFile::_repairCard 32 KB; createFile and deleteFile 16 KB; insertGci, format, renameFile and setStatus 8 KB.
  aurora_card_raw_* use 80 KB, but nothing in the game calls those.
- Game processes ran on libco stacks of at least 64 KB (src/game/process.c). Once a card opened, the stack overflowed
  into the malloc heap. The symptoms were SIGSEGV in libvulkan_radeon, or "free(): invalid size".
- Upstream's 148b46d2 raised its stacks to 1 MB in the same commit.
- Runs (party.script, `--match 0@1500 --turbo`, fresh user dir so the card is created and opens):
  - 64 KB: crashed in mode select.
  - 1 MB, 128 KB and 256 KB: all ran to "match over at frame 96948".
- The new minimum is 256 KB. That is twice the smallest size seen to work. It is not 1 MB, because on the web each
  process stack is real wasm memory.

Hash logs:
- With the card open, the new desktop build's party.script hash log is byte-identical to the old build's (main
  70d6ff0a) over all 135000 frames. This holds at 128 KB and at 256 KB.
- So the one-frame difference at 80670 (flag (1,28), the star-get stream) came from the no-card run, not from the
  aurora bump.

Web build (never built in the first session). Three fixes:
- (a) 0004-emscripten now also guards the WebGPU logging callbacks, because wgpu::LoggingType is not in
  emdawnwebgpu. It also casts a uint64_t to size_t in texture_replacement.cpp's remove_mipmaps, which fixes a wasm32
  narrowing error.
- (b) New patch 0022-web-gx-fifo-inline. Aurora's new GX fifo worker thread threw std::system_error at
  aurora_initialize, and the web has no threads. On `__EMSCRIPTEN__` the fifo now uses its existing
  ProcessingMode::Inline.
- (c) New patch 0023-web-end-frame-no-yield. Aurora runs its end_frame work through a std::function, and 0004's
  process_events yields (emscripten_sleep(0)) inside it. Asyncify does not instrument C++ indirect calls
  (tools/web_asyncify_list.py), so the first frame trapped with "unreachable" in render_worker::enqueue_end_frame.
  A WEB_DEBUG=1 build showed the names. On the web the callback now only calls ProcessEvents. aurora_update already
  yields once a frame.
- To find the first exception's stack, a scratch copy of tools/web_check.mjs set Debugger.setPauseOnExceptions 'all'.
  Its paused handler printed the stack and resumed. The release build's names were enough to see
  aurora::gx::fifo::init -> std::jthread.
- Web party.script hash log (release build, WEB_FAST=1): all 135000 frames identical to the old desktop build's.
  "match over at frame 96948". hashdiff prints only the usual web/desktop heap-layout note at frame 0.

Other checks:
- Desktop two-peer pair (N148 harness research/journal/2026-10-29-n148-start-unready/harness/run.sh; apply.py's hook
  in netplay.c/online.cpp, removed again afterwards): lobby through the real LobbyWindow, match started. Host and
  guest hash logs identical over 15784 frames (board w01, two minigames). No desync.
- Board-load frame capture with the card open (harness/shots_run.sh, 1480-1700 every 2 loops): 111 frames, 0 black.
- Keyboard: real key events go to the hidden game window through Hyprland's Lua dispatcher:
  `hyprctl eval "hl.dispatch(hl.dsp.send_shortcut({ mods = '', key = 'Down', window = 'pid:<game pid>' }))"`.
  The game's pid is the child of `timeout`, not timeout's own pid. `hyprctl dispatch sendshortcut` is the old syntax
  and fails on this Hyprland.
  - Prelaunch menu: Down, Down, Up, Return moved the highlight Play -> Online -> Settings -> Online, and opened the
    Online window. One step per key, no doubled input.
  - Online window: PageDown twice went Host -> Join -> LAN.
  - Shots came from PB_LIFECYCLE_TEST uishot steps every 60 loops. The harness is harness/keys_run.sh.
- Builds:
  - Desktop: `linux-default-relwithdebinfo`.
  - Web: tools/web.sh, release and WEB_DEBUG.
  - Windows MinGW: tools/build.sh windows. The zip was written. The linker printed one ".rsrc merge failure:
    duplicate leaf ... VERSION" line, a warning.
  - Android arm64: cmake preset android-arm64 with NDK 29.0.14206865.
  - With NDK 28.2 the Android build fails. Aurora 51797212 uses std::jthread and std::stop_token, which NDK 28's
    libc++ lacks. CI (.github/workflows/build.yml) and Gradle (newest installed NDK) both use NDK 29, so nothing needs
    to change. The android-build-env note about NDK 28 is outdated.
- web_pair (tools/web_pair.mjs, 2 tabs, 300 s, release web build): PASS. Both tabs reached turn 3 and started 2
  minigames (frames a=18234, b=18233), with no desync lines and "menu processes killed 1" on both.

## Not verified

- tools/check.sh: run by `agent-runner done` (the gate), not separately.
- Android and iOS on a device, and Windows under wine: only built (Android, Windows) or not built at all (iOS: no
  task-specific iOS change; its build needs tools/ios-ipa.sh and was not run). The new 256 KB process stacks cost
  more memory per process on phones and the web; not measured.
- Touch in the lobby itself (a tap was checked on the prelaunch menu only, below). The layer passes every
  non-controller event, touch included, to aurora's RmlUi touch handling. The old aurora 514339438 also sent fingers
  to RmlUi (ProcessTouchStart...) beside our own `handle_touch_menu_tap`, so this matches what happened before.
  Checked: N141's tap harness (research/journal/2026-10-28-n141-home-screen/harness: harness.diff applied for the
  run and removed again, plus `n141_harness.cpp` added to files.cmake): `PB_TAPS=Online@400` on the prelaunch
  menu gave a hit-test ok tap, and the top document went from Prelaunch to OnlineWindow at frame 460. One tap
  opened it once.

## Next steps

- None needed for this task.
- Possible follow-up: measure the web build's peak memory with 256 KB stacks (tools/web_check.mjs renderer VmHWM
  harness from N140).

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
- `keys_run.sh <name> <keys...>`: real key presses through Hyprland to the game window on the prelaunch menu, uishots
  every 60 loops, in `.n152-runs/keys/<name>/`.
