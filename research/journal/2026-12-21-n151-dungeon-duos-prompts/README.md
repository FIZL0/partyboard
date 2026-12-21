# N151: Dungeon Duos prompt shows GameCube button

Report: 2026-10-30, USA Rev 1, iPhone with an Xbox Series X pad, v0.1.5.
In Dungeon Duos (m432, overlay 40), the bubble prompt at a wall switch showed the GameCube button.

Task: find what the prompt is, why it is not swapped, fix it. Re-sweep the minigames for prompts that N150 (research/journal/2026-10-29-n150-minigame-button-art) missed.

## Result

On desktop Linux, every m432 prompt is redrawn correctly.
The prompts are B, X, Y, and L/arrows/R.
Each is drawn in GameCube (original), Xbox, PlayStation, keyboard, and Touch.
The Auto family with a virtual Xbox Series X pad also draws Xbox.
The GameCube look on the phone was not reproduced here. No code bug was found in the swap.

Likely cause on the phone (not verified): the Touch family.
Auto picks Touch for port 0 while the on-screen touch pad is shown.
Touch's glyphs are the GameCube-style touch pad's own art, so the prompt looks like GameCube.

Change made: `src/port/button_art.cpp` now always writes one line per picture, port and family to the log.
Example line: `button_art: ovl 40 m405/m432 B port 0 -> Xbox`.
The line goes to stderr, and onto `logs/partyboard.log` on every platform. GameCube is included.
Before, it was written only with the `PB_ICON_LOG` test variable, and never for GameCube.
The next report's `partyboard.log` shows which family each prompt was drawn for. Pictures only; nothing else changed.
The per-sprite seat lines (`button_art: sprite N is player P's`) stay behind `PB_ICON_LOG`, since they are one line per sprite (36 in m432). Only the once-per-picture family line is always on.
The log reaches `partyboard.log` through the existing stderr tee (N109). That tee was not re-checked on a phone in this task.

## What the prompt is

m432 makes 9 esprites per player from m432 data files 31-39.
- `include/REL/m432data.h`: `lbl_1_data_288`.
- `src/REL/m432Dll/main.c`: `fn_1_C33C` picks which sprites to use. `fn_1_BAA8` places them over the player.

The files:
- 31: small speech bubble.
- 32: wide bubble.
- 33: two arrows (left and right).
- 34: white plus. Unused by the tables.
- 35: B. 36: L. 37: R. 38: Y. 39: X.
- Files 35-39 are 24x24 RGB5A3. The bubbles are larger.

Switch kinds, from the switch's flags `& 0xF00`:
- `0x100`: bubble and B. These are the "a" wall switches at the start.
- `0x200`: bubble and X.
- `0x400`: bubble and Y. These are the "c" switches further on.
- `0x800`: wide bubble, L, arrows, and R. This is the raised "e" switch at the end, z=-15220.

There is no A, Z, or stick prompt.

All five button bitmaps have texel hashes that match N150's `kArt` entries exactly (checked with `arthash.py`). So they are known pictures.

## Checked

- Reached the B wall switch by walking. The script `up.script` sends START at frame 300, then all four sticks straight up (0,100) from frame 400.
  Seats 1 and 3 reach their first B switch by about frame 690.
  The B wall-switch prompt was captured in four families: GameCube (the original GC B), Xbox (Xbox B), PlayStation (circle), and keyboard (keycap Z).
  The keyboard walk needed N150's `harness.diff` key bindings edited temporarily to bind all four ports, since the seats that reach a switch first are 1 and 3.
  The hash logs of the PlayStation and keyboard walks are byte-identical to the GameCube walk (1300 frames).
- X, Y, and L/R prompts were not reached by walking. The teams must open the Bowser doors first.
  A 3000-frame B-mashing run only got to z=-4500. The Y switch is at z=-6200.
  These prompts were shown with a temporary hook (`harness-m432.diff`, `PB_N151_PROMPT`).
  The hook uses seat 0 for B, seat 1 for X, seat 2 for Y, and seat 3 for L/R.
  It uses the same sprites and draw path. With seat 0 alone human, it cycles seat 0 through the kinds.
  Captured in every family listed in the Result.
- Hash logs are byte-identical between GameCube and Xbox, PlayStation, keyboard, Touch, and Auto with a virtual pad.
  The forced-prompt runs were 800 frames. The walking run was 1300 frames.
  The walking runs compared GameCube with Xbox, PlayStation and keyboard.
- The new log line works. A GameCube run logs `button_art: ovl 40 m405/m432 B port 1 -> GameCube`, and the lines are in `logs/partyboard.log`.
- COM teammates: a COM seat's prompt is drawn for the first human player's port (`button_art`'s `default_port`). With one Xbox pad, it shows Xbox. Seen in the forced runs where only seat 0 was human (`HUMAN=1`): the COM seats' prompts showed port 0's keycaps C, S, and Q/W.
- `tools/check.sh` runs as the gate of `agent-runner done` (the merge test). Its result is in the task's history, not here.

## The re-sweep

- Unpacked every minigame archive (m401-m462), plus `instfont`, `gamemes`, and `mgconst`.
- Dumped all sprite bitmaps with N150's `disc_data.py`, `unpack.c`, and `gxart.py`.
- Looked at contact sheets of every sprite of 64x64 or smaller in the m4xx archives. That is 213 images.
- Button letters found: only m405 68-71 (A, B, L, R) and m432 35-39 (B, L, R, Y, X). All are already in `kArt`.
- The other small sprites are effects, faces, items, bubbles, arrows, plus signs, and number tiles.
- Matching is by texel hash anywhere. A copy of a known picture in another archive is caught too.
- N150's full sweep (every sprite and model texture on the disc) stands. Nothing new was missed.

## Tried / failed

- The worktree's aurora submodule held an older version of patch `0011-gfx-negative-viewport` (from N105, before the Safari change). Configure failed with "0011-gfx-negative-viewport.patch doesn't apply".
  Fix: reversed the later patches 0016 to 0011-turbo, then the old 0011 (from commit `a5460516`). Configure then applied the current set.
- First walk used the stick at (90,70), as the brief said. It walked players into the Bowser blocks, not next to a switch. No prompt by frame 1800.
  Straight up (0,100) reaches the first B switches.
- A temporary switch-position log (in `harness-m432.diff`) gave each side's switch list:
  - Side 0: a1 (-1050,-2900) B, a3 (-1050,-5300) B.
  - Side 1: a0 (-550,-1700) B, a2 (-550,-4100) B.
  - Both: c0 (-1050,-6200) Y, c1 (-550,-7800) Y, c2 (-1050,-8600) X, c3 (-550,-10200) X.
  - e0 and e1 at y=1000, z=-15220, L/R. X is mirrored for sides 2 and 3.
- Keyboard first showed `?` for X, Y, L, and R. Cause: a forced keyboard family on ports 1-3, which have no keys bound in a `--script` run.
  With seat 0 as the only human (`HUMAN=1`), every prompt shows port 0's keys.

## Tools (this directory)

- `run.sh <out> <family|auto> <overlay> <script>`: N150's `run.sh`, run on `build/n151-shot`. That is a desktop build with `-DPB_FCO_BOOT`.
  It adds N150's `harness.diff` for `EVERY=n` frame capture and `KEYS=1`. Takes `HUMAN` mask and `LIMIT` seconds.
- `up.script` and `walk.script`: input scripts.
- `harness-m432.diff`: temporary, not committed into the source. Adds `PB_N151_PROMPT` and the switch and player position log.
- Auto with a virtual pad: `PB_LIFECYCLE_TEST="padon@5,padlog@200"` with family `auto`.
- `run.sh` with `VPAD=1` sets `PB_LIFECYCLE_TEST="padon@5,padlog@200"` (N143's virtual Xbox Series X pad). Family `auto` sets no `PB_ICON_FAMILY`.
- `PB_N151_PROMPT` needs `harness-m432.diff` applied.
- Shots and dumps stay in `.n151-runs/` and in the session scratchpad. They are disc art and are not committed.

## Not verified

- The iPhone with the Xbox pad (the reported device). No iPhone was available here.
  The Touch-family explanation is a guess.
  To check on v0.1.8 or later: walk up to a wall switch in Dungeon Duos with the Xbox pad, without touching the screen. The Xbox B should show.
  The new log line says which family was used.
- X, Y, and L/R prompts were not reached by walking. They were only shown by the temporary hook, through the same sprites and draw code.
- Real-party path (board, then Dungeon Duos as a party minigame): only the boot jump into the overlay was run.
  Sprite matching is by hash at every `HuSprAnimRead`, so it should not depend on the path.
- Online remote seats: not run.
  A remote human seat shows this copy's family for that port. Auto falls back to Xbox when no local pad is on that port.
  It shows GameCube only if a GameCube adapter or the setting says so.
- Windows, Android, iOS, and browser builds were not built. The change is one C++ file, compiled everywhere.
- The brief's frame-capture sweep of every minigame's play (GameCube vs Xbox vs PlayStation) was not done. The sprite-sheet sweep covered sprites up to 64x64 in the m4xx archives. Larger sprites and model textures rest on N150's full sweep.
  A picture missing from the table stays the same in every family, so frame diffs cannot find it.
  A frame sweep per minigame would need a script per minigame to reach its prompts.
