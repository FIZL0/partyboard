# T9: the "Try these by hand" list, worked through by an agent

The list (Needs you, `outcome-by-hand`, stored in the main checkout's `.runner/outcome/by-hand.json`) held 8 checks
from 8 landed tasks. Each is below with what was done and the result.

What this machine can reach (looked up first):
- iPhone 15 Pro on this desktop's USB (go-ios rig, ~/.claude/ACCESS.md). Party Board v1.0.0 (2026-11-18 build) is
  installed. The screen is shared with iFizBox's phone lock (`tools/ui-15.sh`).
- No Android phone: `adb devices` lists none. Android emulator AVD hst34 (x86_64, Android 14).
- wine + gamescope for the Windows MinGW build; a Windows Server VM (Docker, no GPU).
- t490 was "missing" (cannot be reached) in the runner's tool state.
- macOS: not a target (AGENTS.md), and there is no Xcode here.

## Checks

### N152 (aurora bump): "Android and Windows on a real device or wine (built only)" — PASS, dropped

- Windows under wine. `tools/build.sh windows` on main 0d28ab1a (includes N152's bump). The package was unzipped
  into the scratchpad, with wine's `vulkan-1.dll` copied beside the exe and config
  `{"backend.graphicsBackend": "vulkan", "video.enableVsync": false}`. A fresh wine prefix. N145's
  `harness/runwine.sh` (headless gamescope) ran
  `--script tools/netplay/mash-a.script --turbo --match 0@1500 --hash-log ...`.
  - It logged "match start: killed 2 menu processes" and "script ended at frame 17400, hash 35F0AB781EC2B38C".
    That is the same end hash as N138/N145 had before the bump.
  - A Linux build (linux-default-relwithdebinfo) of the same tree ran the same command and gave the same end hash.
    `tools/netplay/hashdiff.py` on the two logs says `identical: 17400 frames`. The overlays are
    -1, 1, 74, 89, 3, 16, 84, 89.
  - The raw files differ in only two ways. The wine log has CRLF line ends. Its `heap=` side field differs from
    frame 0. `heap=` is not part of the frame hash, and hashdiff ignores it.
- Android: T8 (after N152, B3 and T7 had landed) ran the x86_64 APK on the emulator. It booted into the intro movie.
  See T7 below.

### T7 (stale musyx checkout): "APK install and run on a device or emulator" — PASS, dropped

- T8 ran it after T7 landed (T8's base 681744a9 contains T7's 5d1cfc95). The x86_64 APK booted into the intro movie
  on the emulator.
- Run again here on main 0d28ab1a.
  `platforms/android: ./gradlew :app:assembleDebug -Ppartyboard.nativeAbis=x86_64` with JDK 21 and NDK 29 built
  the APK. It installed on AVD hst34, launched, and a screenshot showed the intro movie with the
  "No controller assigned" notice over it.

### N153 + T8 (movie player): "the movie's sound on Android" — PASS on the emulator, dropped (phone ear check folded into B3's)

Earlier runs used `-audio none`, so the movie's sound was never heard. The emulator has a wav audio driver.
`QEMU_AUDIO_DRV=wav QEMU_WAV_PATH=<file>` writes the guest's output to a file. Nothing reaches the speakers:
`pactl list sink-inputs` showed no emulator stream.
- Setup. The emulator ran with `-no-window -gpu host -feature Vulkan -no-snapshot-save` and `DISPLAY` from a
  headless gamescope. That gamescope runs a `sleep`, not the emulator itself: with the emulator as gamescope's
  child, gamescope quit when the launcher returned and took the emulator down with it ("failed to read Wayland
  events: Broken pipe"). Without a `DISPLAY`, `-gpu host` fails with "Could not start renderer" and qemu stays
  alive holding the AVD lock. That process was stopped by its pid.
- Result. The game opened AAudio ("Audio output: 48000 Hz, 2 channels"). `dumpsys audio` showed its player started.
  The wav has 105 s of sound from launch.
- Is it the movie's sound? A desktop run of the same tree, offline with no input
  (`SDL_AUDIO_DRIVER=disk`, 115 s, it logged "Size 1352c0"), has the same shape:
  - desktop: loud 1-17 s, fade at 17-19 s, silent at 19-20 s, loud at 21-23 s, quiet at 24-26 s, loud from 27 s
  - emulator: loud 1-17 s, fade at 17-19 s, silent at 19-25 s, loud at 26-28 s, quiet at 29-31 s, loud from 32 s
- Level. The emulator's level is about 33 dB under the desktop's (RMS about 70-190 against 3000-6500). Its media
  volume was 5 of 15 (`cmd media_session volume --stream 3 --get`).
- Not explained: the silent gap at about 19 s lasts about 5 s on the emulator and 1-2 s on the desktop. After the
  gap the emulator's sound has the same pattern, about 4 s later. So the movie's sound stopped, or the game stalled,
  for about 4 s on the emulator. The emulator's speed says little about a phone, so no bug was filed. Listening for
  a pause about 20 s into the intro is added to the Android phone check (B3's) below. A low-priority research
  task was filed to find the cause on the emulator.
- The harness is in harness/: `wavrms.py` gives the RMS per second of a wav, or of a raw S16LE file with a rate
  and a channel count.

### T2 (macOS link of libdol.dylib) — dropped without running it (skipped: not a target)

AGENTS.md: "macOS and tvOS are not targets: don't build, test or fix for them". There is also no Xcode here: the
MBA has Xcode 26.3 but belongs to iFizBox's WebDriverAgent rebuilds. A check for a platform the project does not
ship needs no person.

### N151 + F1 (Dungeon Duos button prompts on iPhone with an Xbox pad) — kept, merged into one

Both say the same thing; F1's wording (it names the log to pull) is kept, N151's is dropped. It needs a person:
the Xbox Series X pad has to be paired with the iPhone by hand, and a minigame played. The phone build is v1.0.0
(2026-11-18); no tag contains N151 (34d1ddb9), so the check waits for the next release (1.0.1). Once it is played,
an agent can pull `Documents/logs/partyboard.log` over USB with `ios fsync` (F1's journal) and read the
`button_art` lines.

### T8 (iOS movie sound) — kept

The iPhone 15 Pro is on USB, but its build (v1.0.0) predates the movie player (no tag contains 764cf6da), and its
sound can only be heard, not recorded, from here. Wait for 1.0.1, then listen to the intro movie.

A current build was not side-loaded onto the iPhone for either iPhone check. Both need a person anyway (pairing
the pad, listening), and 1.0.1 is already queued. The only valid signing identity here is a `com.ryha.*` dev
profile, so a side-loaded build would install as a second app beside the real one, with its own disc copy and
saves.

### B3 (arm64 APK on a real Android phone) — kept, with the movie sound added

`adb devices` lists no phone. The only emulator images here are x86_64. No tag contains B3 (54eb008c) yet.

## The list now

Three checks, each needing a real device and a person:
1. iPhone + paired Xbox pad: Dungeon Duos wall switch shows the Xbox button (F1; N151 merged in).
2. iPhone: the intro movie plays with sound (T8).
3. Android phone (arm64): the game starts (Hudson logo), and the intro movie's sound plays without a pause about
   20 s in (B3, with N153/T8's Android sound).

The list lives in the main checkout's `.runner/outcome/by-hand.json` (runner state, not in git). There is no
runner command to drop one check, so the file was edited: T2, N152, N153, T7 and N151 were removed. F1's, T8's and
B3's checks were reworded, each saying why it needs a person and that it needs version 1.0.1 or later.

## Not verified

- Real Windows: only wine. The Windows VM has no GPU, and N138 found wine's Vulkan was the only working path.
- The 4 s silence in the emulator's intro sound: no cause found (an emulator stall, or a real pause). It is on the
  Android phone check.
- The three device checks above, for the reasons given there.
