# T6: configure checks out extern/musyx's recorded commit

A reused slot worktree kept N153's musyx 15e2d06d, and the Android build failed in synth.c
(`musyxDebuggerIsPaused` undeclared) until musyx was checked out by hand (B3 journal). aurora_patches.cmake already
goes to the superproject's recorded aurora commit at configure (N152); musyx_patches.cmake did not.

## What I did

`cmake/musyx_patches.cmake` now does what aurora_patches does before applying patches: `git rev-parse
HEAD:extern/musyx` (the recorded commit) against extern/musyx's HEAD; when they differ, remove the files the patches
create (none today, kept for parity), `git checkout -f -q <recorded>` (drops the old patch results), then the
patch loop applies the patches to that tree.

## Check

1. `git -C extern/musyx checkout -f -q 15e2d06d`, then applied 0001-snd3d-no-listener-pan there (a patched tree on
   the wrong commit, as the slot had). `git submodule status` showed `+15e2d06d… extern/musyx`.
2. `cmake --preset linux-default-relwithdebinfo` printed
   `extern/musyx: at 15e2d06d…, the superproject records dc56c921…: checking it out` and
   `extern/musyx: applied …/0001-snd3d-no-listener-pan.patch`.
3. `git submodule status extern/musyx`: ` dc56c921… extern/musyx (dc56c92)` (no `+`).
4. `cmake --build --preset linux-default-relwithdebinfo`: passed (172/172, links partyboard).

## Not verified

- The Android build itself after the fix (the brief's check is the linux preset; the change is platform-neutral
  configure code).
