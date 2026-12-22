#!/bin/sh
# N152: game frames (aurora_capture_frame, PB_LIFECYCLE_TEST shot steps) every 2 loops from loop 1480 to 1700,
# across the board's load (party.script, --match 0@1500, board overlay from frame ~1502), no turbo, vsync off,
# cold pipeline cache (fresh user dir). run.sh <name> <repo dir with build/linux-default-relwithdebinfo>
S=/home/ryha/runs/partyboard/s1/.n152-runs/shots/$1
mkdir -p "$S/png" "$S/home/.local/share/MarioPartyRD/Party Board"
printf '{"video.enableVsync": false}\n' > "$S/home/.local/share/MarioPartyRD/Party Board/config.json"
steps=""
i=1480
while [ $i -le 1700 ]; do
  steps="$steps${steps:+,}shot@$i"
  i=$((i + 2))
done
cd "$2/build/linux-default-relwithdebinfo" || exit 1
env XDG_DATA_HOME="$S/home/.local/share" HOME="$S/home" PB_LIFECYCLE_TEST="$steps" PB_LIFECYCLE_SHOT="$S/png" \
  timeout -s KILL 300 ./partyboard --script "$2/tools/netplay/party.script" --match 0@1500 > "$S/out.txt" 2>&1 < /dev/null
echo "exit $?"
