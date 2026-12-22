#!/bin/sh
# T8: N153's run_intro.sh, with run dirs in .n153-t8-runs/ (gitignored by .n[0-9]*/).
# run_intro.sh <name> <script> [extra partyboard args...]
# Shots (PB_THP_SHOT temp hook) in .n153-t8-runs/<name>/shots, audio (SDL disk driver) in out.raw, hash log hash.log.
# The PB_THP_SHOT hook is a temporary edit in src/game/thpmain.c (T8Shot, not committed; `git apply` shot_hook.diff
# here, rebuild, and `git restore src/game/thpmain.c` after): after both THPSimpleDrawCurrentFrame calls it captures
# movie frames 30, 300, 900 and 1700 with aurora_capture_frame and logs each as "THPSHOT frame N".
# Give <script> as an absolute path (intro.script here): the game runs in the build dir.
R=$(cd "$(dirname "$0")/../../../.." && pwd)
S=$R/.n153-t8-runs/$1
script=$2
shift 2
mkdir -p "$S/shots" "$S/xdg/MarioPartyRD/Party Board"
printf '{"video.enableVsync": false, "backend.skipPreLaunchUI": true}\n' > "$S/xdg/MarioPartyRD/Party Board/config.json"
cd "$R/build/linux-default-relwithdebinfo" || exit 1
env XDG_DATA_HOME="$S/xdg" HOME="$S" PB_THP_SHOT="$S/shots" SDL_AUDIO_DRIVER="${DRIVER:-disk}" \
  SDL_AUDIO_DISK_OUTPUT_FILE="$S/out.raw" \
  timeout -s KILL "${LIMIT:-300}" ./partyboard --script "$script" --hash-log "$S/hash.log" "$@" > "$S/out.txt" 2>&1 < /dev/null
echo "exit $?"
