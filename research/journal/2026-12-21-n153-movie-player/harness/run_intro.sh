#!/bin/sh
# N153: scripted intro run. run_intro.sh <name> <script> [extra partyboard args...]
# Shots (PB_THP_SHOT temp hook) in .n153-runs/<name>/shots, audio (SDL disk driver) in out.raw, hash log hash.log.
# The PB_THP_SHOT hook is a temporary edit in src/game/thpmain.c THPViewSprFunc (not committed): it calls aurora_capture_frame at movie frames 30, 300, 900 and 1700, and logs each frame as "THPSHOT frame N".
R=/home/ryha/runs/partyboard/s1
S=$R/.n153-runs/$1
script=$2
shift 2
mkdir -p "$S/shots" "$S/xdg/MarioPartyRD/Party Board"
printf '{"video.enableVsync": false, "backend.skipPreLaunchUI": true}\n' > "$S/xdg/MarioPartyRD/Party Board/config.json"
cd "$R/build/linux-default-relwithdebinfo" || exit 1
env XDG_DATA_HOME="$S/xdg" HOME="$S" PB_THP_SHOT="$S/shots" SDL_AUDIO_DRIVER="${DRIVER:-disk}" \
  SDL_AUDIO_DISK_OUTPUT_FILE="$S/out.raw" \
  timeout -s KILL "${LIMIT:-300}" ./partyboard --script "$script" --hash-log "$S/hash.log" "$@" > "$S/out.txt" 2>&1 < /dev/null
echo "exit $?"
