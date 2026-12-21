# F1: Dungeon Duos prompts, next try

Follow-up to N151 (research/journal/2026-12-21-n151-dungeon-duos-prompts). The report is still the one from
2026-10-30: iPhone with an Xbox Series X pad, v0.1.5. The prompt at a wall switch showed the GameCube button.
N151 found no bug on desktop. It added a log line saying which controller family each GameCube picture is drawn for.

## What the phone has

The iPhone 15 Pro is on this desktop's USB (go-ios rig, ~/.claude/ACCESS.md).
Reading files from the app needs no screen and no phone lock:
`ios fsync --app=com.mariopartyrd.partyboard pull --srcPath=/Documents/logs/partyboard.log --dstPath=<dir>`.

- Installed: Party Board v1.0.0, built 2026-11-18 from main 8f9ded22.
- `Documents/logs/partyboard.log` is from a session on 2026-11-20. It shows boot, foreground, background and quit,
  with "0 controller(s)". No minigame was played, and there are no `button_art` lines.
  That build is older than N151, so it would not have written them anyway.
- `Documents/config.json` holds `null`.
- No tagged release contains N151 (`git tag --contains 34d1ddb9` lists none). So no phone build can write the line yet.

So there is no new evidence from the phone, and nothing new to compare with N151's findings.

## Code read again (no bug found)

- `button_art.cpp` picks the family on every draw (`pb_button_art_sprite_anim` calls `pb_button_icons_family`
  each time). A family cannot get stuck from an earlier frame.
- Auto (`auto_family`, button_icons.cpp) gives Touch only while `touch_pad_shown()`, which is true after a touch.
  A pad button press, or a stick moved past the threshold, hides it (touch_pad.cpp `handle_event`).
  So walking with the Xbox pad should end Touch.
  Note: `touch_pad_shown()` is `shown && enabled()`, not `live()`. A tap on a menu also sets `shown`.
  This is harmless as long as the pad is used afterwards.
- Auto gives GameCube only for a GC adapter or the 057e:2073 Switch GameCube pad. An Xbox Series X pad gives Xbox,
  and an unknown SDL type also gives Xbox.
- The Button Icons setting (Settings > Input) wins over Auto. If it is set to GameCube, every prompt is GameCube.

## Change

The always-on log line now also says why the family was chosen. Example:

    button_art: ovl 40 m405/m432 B port 0 -> Xbox (Auto: 'Xbox Series X Controller' 045e:0b13 type 3)

The reason in brackets is one of these:
- `setting <name>`: the Button Icons setting.
- `PB_ICON_FAMILY`: the test hook.
- `Auto: on-screen pad shown`
- `Auto: keyboard`
- `Auto: no controller`
- `Auto: '<name>' vid:pid type N [GC adapter]`: SDL's controller name, ids and type.

The next phone log then tells the possible causes apart. Pictures and logging only: the game state is unchanged.

## Checked

- `tools/check.sh`'s CMake build (desktop preset) builds with the change.
- `build/f1-fco` (the desktop preset with `-DPB_FCO_BOOT`) jumps into Dungeon Duos. It uses `run.sh` here and
  N151's `up.script`: seat 0 human, 1300 frames, and seat 0 reaches its B wall switch.
- Auto with N143's virtual Xbox pad (`VPAD=1`) logs:
  `button_art: ovl 40 m405/m432 B port 0 -> Xbox (Auto: 'N143 virtual pad' 045e:0b13 type 3)`.
  The instruction screen's START and Z log `-> Xbox (Auto: no controller)`, because they load before the pad
  is attached at loop 5.
- The same run with Button Icons set to GameCube (`ICONS=5`) logs `-> GameCube (setting GameCube)` for all three.
- The two runs' hash logs are byte-identical.
- Spec review fixes: the reason text now copies `pb_button_icons_family`'s own fallbacks.
  - A Button Icons value out of range gives Auto's reason.
  - A `PB_ICON_FAMILY` value that names no family gives Auto's reason too.
  - A line is written once per reason, not just once per family. GameCube from the setting and GameCube from a
    GC adapter are two lines.
- Re-run with `PB_ICON_FAMILY=bogus`: it logs `-> Xbox (Auto: 'N143 virtual pad' ...)`, and the hash log is
  byte-identical to the Auto run.
- The brief's sweep (small sprites of every minigame) is N151's. It found only m405 68-71 and m432 35-39, both
  already in the table. It was not redone here, since no code that finds pictures changed.

## Not verified

- The iPhone with the Xbox pad. That needs the person: pair the pad, play Dungeon Duos on a build that contains
  N151 and F1, and walk to a wall switch. The log can then be pulled over USB with the command above, with no
  person needed.
- Windows, Android, iOS and browser builds were not built. The change is one C++ file, and it uses only
  aurora PAD calls and settings that button_icons.cpp already uses on every target.
