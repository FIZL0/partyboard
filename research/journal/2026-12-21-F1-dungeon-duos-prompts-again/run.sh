#!/bin/bash
# F1: N151's run.sh on build/f1-fco (the desktop preset with -DPB_FCO_BOOT), without N150's harness.diff.
# run.sh <out dir> <family: gamecube|xbox|playstation|keyboard|auto> <overlay index> <script>
# HUMAN=<seat mask> (default 15), VPAD=1 attaches N143's SDL virtual Xbox Series X pad at loop 5;
# family "auto" sets no PB_ICON_FAMILY. ICONS=<0..5> writes game.buttonIcons into config.json. LIMIT = seconds.
set -e
OUT=$1; FAM=$2; OVL=$3; SCRIPT=$4
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-1}
mkdir -p "$OUT/xdg/MarioPartyRD/Party Board"
OUT=$(cd "$OUT" && pwd)
printf '{\n    "backend.skipBootSequence": true,\n    "backend.skipPreLaunchUI": true%s\n}\n' \
    "${ICONS:+,
    \"game.buttonIcons\": $ICONS}" >"$OUT/xdg/MarioPartyRD/Party Board/config.json"
FAMENV=PB_ICON_FAMILY=$FAM
[ "$FAM" = auto ] && FAMENV=PB_F1_FAMILY_AUTO=1
env $FAMENV ${VPAD:+PB_LIFECYCLE_TEST=padon@5,padlog@200} PB_FCO_OVL=$OVL PB_FCO_HUMAN=${HUMAN:-15} PB_FCO_INST=1 \
    XDG_DATA_HOME="$OUT/xdg" HOME="$OUT" \
    timeout -s KILL ${LIMIT:-120} "$ROOT/build/f1-fco/partyboard" --script "$SCRIPT" --turbo --hash-log "$OUT/hash.log" \
    >"$OUT/out.txt" 2>&1 || true
echo "$OUT: $(wc -l <"$OUT/hash.log" 2>/dev/null) frames"
grep -a "button_art:" "$OUT/out.txt" | sort | uniq -c | head -30
