#!/bin/bash
# N152: real keyboard events (Hyprland sendshortcut to the game window's pid) on the prelaunch menu; uishot every
# 60 loops. run.sh <name> <keys...> (one key every 4 s, after 12 s). Out: .n152-runs/keys/<name>/
S=/home/ryha/runs/partyboard/s1/.n152-runs/keys/$1
shift
mkdir -p "$S/png" "$S/home/.local/share/MarioPartyRD/Party Board"
printf '{"video.enableVsync": false}\n' > "$S/home/.local/share/MarioPartyRD/Party Board/config.json"
steps=""
for i in $(seq 60 60 6000); do steps="$steps${steps:+,}uishot@$i"; done
cd /home/ryha/runs/partyboard/s1/build/linux-default-relwithdebinfo || exit 1
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-1}
env XDG_DATA_HOME="$S/home/.local/share" HOME="$S/home" PB_HOME_MUSIC=0 PB_LIFECYCLE_TEST="$steps" \
  PB_LIFECYCLE_SHOT="$S/png" timeout -s KILL 120 ./partyboard > "$S/out.txt" 2>&1 < /dev/null &
G=$!
sleep 12
W=$(ps -o pid= --ppid $G | tr -d ' ')
echo "timeout $G game $W" >> "$S/keys.txt"
for k in "$@"; do
  echo "$(date +%s.%N) key $k" >> "$S/keys.txt"
  hyprctl eval "hl.dispatch(hl.dsp.send_shortcut({ mods = '', key = '$k', window = 'pid:$W' }))" >> "$S/keys.txt" 2>&1
  sleep 4
done
sleep 4
kill -9 $G
wait $G
echo done
