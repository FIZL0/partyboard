# T3: forcing the guest lag in two_endpoints_reach_start

Check for T1's fix (see `research/journal/2026-12-21-T1-lobby-test-race/README.md`). T1 changed
`lobby_c::tests::two_endpoints_reach_start` (`net/src/lobby_c.rs`) to take the settled ver from the host's
"late gone" snapshot and wait for the guest to hold that ver, instead of taking the guest's first "seat 2 empty"
ver. T1 did not force the lagging-guest interleaving; T3 did.

## Tries

1. **Plain CPU load.** Test binary pinned to one core (`taskset`) with 3 busy loops on that core, old (pre-T1)
   test, 10 runs: 10/10 passed. One-core load alone does not make the guest lag enough. Not a useful repro.
2. **Scratch delay (never committed).** In `run_guest`, before handling an incoming message, sleep 2 s when it is
   a `Msg::Room` with `seats[2]` occupied, gated by env `PB_T3_LAG`. The first version delayed every guest
   endpoint, including the late joiner itself, so the late joiner and the guest woke together and the old test
   still passed (2.2 s instead of 0.26 s). Restricted to the guest whose player name is "g".

## Result

- Guest-only delay, old test: 0/5. Every run `same ver: never` after ~21 s; the host's last room was ver 5 with
  seat 2 empty. This is B1's merge-gate failure.
- Guest-only delay, fixed (T1) test: 5/5 passed, ~3 s each. These runs also had 2 busy loops on the test's core.

Runs were sequential. Source was restored to the committed T1 code afterwards (`git diff` on `net/` empty).
Commands: `cargo test --lib --no-run` in `net/`, binaries copied aside, then
`PB_T3_LAG=1 <bin> --exact lobby_c::tests::two_endpoints_reach_start`.

## Conclusion

T1's diagnosis was right, and its fix holds when the guest lags behind the host by the join/leave.

**Not verified**: nothing for the lobby test itself. The delay hook is not kept in the repo, so a future regression
would not be caught by a forced-lag test. That would need a test-only seam in `run_guest`; none was added, to keep
product code unchanged.
