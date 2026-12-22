# T5: `nearby::tests::hosts_listed_and_unlisted` raced its two hosts

## What failed

T4's merge gate (`.runner/merge-gate.log`): both test hosts logged `listed for this network (…, slot 0)`, and the
browse saw only BBBB, so `until(["AAAA", "BBBB"])` timed out after 30 s.

## Why

The test spawned host A, slept 50 ms (wall clock), then spawned host B, and counted on A having written slot 0
by then. On a loaded machine the OS can hold the thread past the 50 ms timer. The fake relay's `yield_now` then
lets the expired timer wake the test task while A sits between its `get` (slot 0 empty) and its `put`. B read
slot 0 while it was still empty, and both hosts wrote it. `host` does find a taken slot, but only at its next
read-back (every other republish, 30-60 s), which is past the test's budget.

Nothing else is shared: the address comes from a random token (each run gets its own relay keys), and the fake
relay's `DOWN` flag is per-thread.

## Fix

The browse starts first, A is spawned, the test waits until the browse lists `["AAAA"]`, and only then does it
spawn B. The order now comes from a condition, not from time. No timeout was widened.

Two hosts in the same slot is also a real product case. It is handled by the read-back and is not what this
test covers, so nothing changed outside the test.

## Checks

- `cargo test --lib nearby::` 8 times in a row: all pass (0.8-1.2 s each).
- The whole `cargo test` in `net/`, twice: 114 passed, 4 ignored.

## Not verified

- The original failure was not reproduced on purpose here (it needs the OS to hold the thread for 50 ms at the
  right moment). The fix removes the ordering-by-sleep, so that window is gone whatever the load.
