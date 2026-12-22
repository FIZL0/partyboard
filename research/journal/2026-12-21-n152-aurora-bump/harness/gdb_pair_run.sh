#!/bin/sh
# N152 temp: party.script under gdb on the old and new builds at once, logging _SetFlag/_ClearFlag of flags (1,28)
# and (1,21) with the netplay frame and a short backtrace. Killed after 720 s (frame ~80700 is reached by then).
S=/home/ryha/runs/partyboard/s1/.n152-runs/flag
OLD=/home/ryha/.cache/claude-tmp/claude-1000/s/943097929546/scratchpad/old
NEW=/home/ryha/runs/partyboard/s1
run() {
  d=$S/$1
  mkdir -p "$d/home"
  cd "$2/build/linux-default-relwithdebinfo" || exit 1
  env XDG_DATA_HOME="$d/home/.local/share" HOME="$d/home" timeout -s KILL 900 gdb -q -batch -x "$S/flag.gdb" \
    --args ./partyboard --script "$2/tools/netplay/party.script" --match 0@1500 --turbo > "$d/out.txt" 2>&1 < /dev/null
}
run old "$OLD" &
A=$!
run new "$NEW" &
B=$!
wait $A
wait $B
echo done
