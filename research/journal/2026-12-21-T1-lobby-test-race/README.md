# T1: `lobby_c::tests::two_endpoints_reach_start` raced the guest's view

B1's merge gate failed it at `same ver: never`. The host's last snapshot was a settled room at ver 5 (late joiner
gone, guest seated with its pick). Nothing was slow: the assert was wrong.

## What it raced

After the late joiner leaves, the test asked the **guest** for a room with seat 2 empty and took that room's
`ver`, then waited for the host to reach it. But a guest that lags (load) may not have seen the late joiner
arrive yet: its room from *before* the join also has seat 2 empty, so it returned an old ver (3 or 4). The host
was already past that and never goes back, so the wait ran out after 20 s.

No shared ports or files: each endpoint binds its own, and the DHT testnet is per test.

## Fix

Take the ver from the host's "late gone" snapshot, then wait until the guest holds exactly that ver with seat 2
empty. Ver only grows, so the guest gets there however late it is; no timeout was changed.

## Checks

- `cargo test --lib lobby_c::tests::` in `net/`: see the commit (passes).
- `tools/check.sh` via `agent-runner done`.

**Not verified**: the exact interleaving was not forced by hand (the fix reads the state the failure log shows:
host at ver 5 while the guest's old ver could not be reached); a reproduction under artificial load was not run,
to keep the slot light beside the others.
