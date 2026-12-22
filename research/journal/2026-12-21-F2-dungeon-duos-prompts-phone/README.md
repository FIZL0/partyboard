# F2: Dungeon Duos prompts, phone check

Follow-up to F1 (research/journal/2026-12-21-F1-dungeon-duos-prompts-again). F2 needs a release that contains
N151 and F1. Then the person plays Dungeon Duos on the iPhone with the Xbox pad, and we read the `button_art` lines
in the phone's log.

## What I found (2026-12-21)

- No tagged release contains F1 or N151. `git tag --contains bced926c` and `git tag --contains 34d1ddb9`
  both print nothing. The newest tag is v1.0.0, from 2026-11-18.
- The iPhone (on this desktop's USB) still has Party Board v1.0.0. `ios apps` shows
  CFBundleShortVersionString 1.0.0.
- I pulled `Documents/logs/partyboard.log` with
  `ios fsync --app=com.mariopartyrd.partyboard pull --srcPath=/Documents/logs/partyboard.log --dstPath=<dir>`.
  It is still the session from 2026-11-20 (boot, foreground, background, quit, 0 controllers) and has no
  `button_art` lines.

So nothing new can come from the phone yet, and I changed no code. The task waits for the next release
(`--until version:1.0.1`). Once that release is out, the person installs it, pairs the Xbox pad, plays Dungeon
Duos and walks to a wall switch. Then the log can be pulled with the command above, and that step needs no person.

## How to read the lines (from F1)

`button_art: ovl 40 m405/m432 B port 0 -> <family> (<reason>)`. Possible reasons:
- `setting <name>`: the Button Icons setting is on (GameCube there explains the report).
- `Auto: on-screen pad shown`: a screen tap turned on the on-screen pad, which gives Touch art.
- `Auto: '<name>' vid:pid type N`: SDL's view of the pad. GameCube here would mean the Xbox pad is reported
  as a GC adapter.

## Not verified

- The phone play-through itself. It needs a release with F1 (none exists yet), plus the person, to install it,
  pair the pad and play.
