# T2: re-run of B1's skipped check (real macOS link of libdol.dylib)

## Goal

See a real macOS link of `libdol.dylib` in the Build Apple jobs of `build.yml` after B1's fix (`cmake/corrosion_macos_sdk.cmake`; see `research/journal/2026-12-21-B1-macos-clt-sdk-link/`).

## What I checked (2026-12-21)

- `gh run list -R mariopartyrd/partyboard -w build.yml -b main`: the latest main run is still 40585626976 (cccbf87e "fix bug 43", 2026-10-27), and it failed.
- `upstream/main` is still cccbf87e. There has been no upstream push since, so there is no new run to read.
- Upstream does not carry B1's fix; the fix lives in the FIZL0 fork. An upstream run would only show whether the runner image change alone fixed the link. The B1 journal notes that thp run 41264409523 on image 20261026 linked fine.
- Fork `FIZL0/partyboard`:
  - `gh api repos/FIZL0/partyboard/actions/permissions` says Actions is enabled, and `gh workflow list` lists Build as active.
  - `gh run list -R FIZL0/partyboard` shows only pages-build-deployment runs. Build has never run, even though origin/main (34166c08) holds B1's fix and receives pushes.
  - `build.yml` triggers only on `push` and `pull_request` (no `workflow_dispatch`), so it cannot be started from here without a push. The task's git fence forbids pushing.

## Likely cause

GitHub keeps workflows copied into a fork turned off until someone opens the fork's Actions tab and confirms enabling them. The API's "enabled" flag does not show that state.

## Result

Check not possible on this machine: no Xcode or macOS SDK, and no way to start a macOS CI run.

## Next

Someone opens https://github.com/FIZL0/partyboard/actions and enables workflows. The next push to the fork's main then runs Build Apple with B1's fix.

**Not verified:** the real macOS link of `libdol.dylib`, for the reasons above.
