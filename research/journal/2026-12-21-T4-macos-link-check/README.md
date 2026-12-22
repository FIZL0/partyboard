# T4: second try at B1's skipped check (real macOS link of libdol.dylib)

## What I checked (2026-12-21)

- Fork `FIZL0/partyboard`: `gh api .../actions/permissions` says enabled, all actions allowed; the
  `Build` workflow is listed `active`.
- The fork's main was last pushed at 2026-12-21T23:56Z, and `build.yml` runs on every `push` (only
  `*.md`/`*LICENSE` ignored). Still, `gh run list -R FIZL0/partyboard` shows only
  pages-build-deployment runs (13 runs total, none of Build).
- So the state T2 found is unchanged: nobody has confirmed "I understand my workflows, go ahead and enable
  them" on the fork's Actions tab, which GitHub asks for once on forks and which the API does not show.

## Result

Blocked on a person: open https://github.com/FIZL0/partyboard/actions and press the button that enables
workflows. The next push to main (the runner merges often) then runs Build Apple with B1's fix.

**Not verified:** the real macOS link of `libdol.dylib`: no Xcode/macOS SDK on this machine and no
Build run on the fork to read.
