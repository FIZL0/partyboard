#!/bin/bash
# N151: one shot run (N150's run.sh on build/n151-shot, with N150's harness.diff applied for PB_N150_EVERY/KEYS).
# run.sh <out dir> <family: gamecube|xbox|playstation|keyboard|auto> <overlay index> <script>
# HUMAN=<seat mask> (default 15), EVERY=<n> captures every n-th frame, KEYS=1 binds the keyboard (N150's harness.diff:
# port 0; the walk runs bound all four ports), VPAD=1 attaches N143's SDL virtual Xbox Series X pad at loop 5
# (PB_LIFECYCLE_TEST padon); family "auto" sets no PB_ICON_FAMILY. PB_N151_PROMPT=1 needs harness-m432.diff.
# LIMIT = seconds (default 200).
set -e
OUT=$1; FAM=$2; OVL=$3; SCRIPT=$4
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-1} # the agent shell has none (N132)
mkdir -p "$OUT/xdg/MarioPartyRD/Party Board" "$OUT/shots"
OUT=$(cd "$OUT" && pwd)
printf '{\n    "backend.skipBootSequence": true,\n    "backend.skipPreLaunchUI": true\n}\n' >"$OUT/xdg/MarioPartyRD/Party Board/config.json"
FAMENV=PB_ICON_FAMILY=$FAM
[ "$FAM" = auto ] && FAMENV=PB_N151_FAMILY_AUTO=1 # no PB_ICON_FAMILY: the game's Auto pick
env $FAMENV ${KEYS:+PB_N150_KEYS=1} ${VPAD:+PB_LIFECYCLE_TEST=padon@5,padlog@200} ${EVERY:+PB_N150_EVERY=$EVERY} PB_FCO_OVL=$OVL \
    PB_FCO_HUMAN=${HUMAN:-15} PB_FCO_INST=1 PB_ICON_LOG=1 PB_ART_SHOT="$OUT/shots" \
    PB_ART_SHOT_DELAYS=${DELAYS:-5,60} XDG_DATA_HOME="$OUT/xdg" HOME="$OUT" \
    timeout -s KILL ${LIMIT:-200} "$ROOT/build/n151-shot/partyboard" --script "$SCRIPT" --turbo --hash-log "$OUT/hash.log" \
    >"$OUT/out.txt" 2>&1 || true
echo "$OUT: $(wc -l <"$OUT/hash.log" 2>/dev/null) frames, $(ls "$OUT/shots" | wc -l) shots"
grep -a "button_art:" "$OUT/out.txt" | sort | uniq -c | head -30
