#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | esc) ;;
    *) echo "usage: e2e/p104.sh tab|esc" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

SHEET=Intake
TABLE="Purchase requests"
EMPTY="missing value"
EXAMPLES="P-100, Atlas Paper, New vendor, Vendor review, P-101, Studio West, Renewal, Purchasing, P-102, Pacific Press, Renewal, Purchasing, P-103, Beacon Labs, New vendor, Vendor review"
FILE=P-104.txt
CONTENT="Northstar Print is a new vendor"

e2e_start "p104-$MODE"
numbers_close_all
finder_close_matching "Carry-"
finder_close_matching "Intake"
finder_close_matching "Vendor review"
[ -n "${E2E_DISPLAY:-}" ] && record_start
app_start --both

wait_for 'Select C6' 30
check "sheet created" $? || finish
line=$(grep -m1 "^Carry will move $FILE from " "$LOG")
INTAKE_DIR=${line#"Carry will move $FILE from "}
SESSION_DIR=${INTAKE_DIR%/*}
SESSION=${SESSION_DIR##*/}
INTAKE=$INTAKE_DIR/$FILE
DEST="$SESSION_DIR/Vendor review/$FILE"
[ -n "$line" ] && [ -f "$INTAKE" ] && [ ! -f "$DEST" ]
check "file starts in Intake" $? "$SESSION"

nap 1.5
numbers_window
check "Numbers window found" $? "$WIN_X,$WIN_Y ${WIN_W}x$WIN_H on display $(display_index)" || finish
record_start
numbers_select C6 $((WIN_X + 533)) $((WIN_Y + 470))
check "click selected C6" $? "selection $SELECTION after $CLICKS click(s) at $CLICKED_AT" || finish

wait_for 'Showing .* in D6' 60
check "ghost offered" $? "$(grep -E 'Showing|Error|selection' "$LOG" | tail -1)" || finish
info "offer latency" "click → ghost $(since "$CLICK_TIME") s"
nap 1.2
shot ghost
D6=$(numbers_cell "$SHEET" "$TABLE" D6)
[ "$D6" = "$EMPTY" ] && [ -f "$INTAKE" ]
check "ghost changes nothing by itself" $? "D6=$D6"

press "$MODE"
KEY_TIME=$(now)
if [ "$MODE" = tab ]; then
    wait_for '^Finder: ' 30
    check "Tab applied both changes" $?
    info "apply latency" "Tab → result $(since "$KEY_TIME") s"
    nap 0.15
    shot result
    FRONT=$(frontmost_bundle)
    [ "$FRONT" = "$NUMBERS_ID" ]
    check "Numbers is in front for the result" $? "front: $FRONT"
    wait_for '^Both changes verified$' 3
    check "result title: Both changes verified" $? "$(grep -i 'verified' "$LOG" | grep -v Outcome | tail -1)"
    grep -q '^Numbers: .*Verified' "$LOG"
    check "Carry reports Numbers verified" $? "$(grep '^Numbers: ' "$LOG")"
    grep -q '^Finder: .*Verified' "$LOG"
    check "Carry reports Finder verified" $? "$(grep '^Finder: ' "$LOG")"
fi
app_finish 10
shot after

D6=$(numbers_cell "$SHEET" "$TABLE" D6)
ROWS=$(numbers_range "$SHEET" "$TABLE" A2:D5)
[ "$ROWS" = "$EXAMPLES" ]
check "rows 2-5 untouched" $? "$ROWS"
if [ "$MODE" = tab ]; then
    [ "$D6" = "Vendor review" ]
    check "read back: D6 = Vendor review" $? "D6=$D6"
    [ -f "$DEST" ] && [ ! -f "$INTAKE" ]
    check "read back: file moved to Vendor review" $?
    grep -q "$CONTENT" "$DEST" 2> /dev/null
    check "read back: file content intact" $?
else
    [ "$D6" = "$EMPTY" ]
    check "read back: D6 still empty after Esc" $? "D6=$D6"
    [ -f "$INTAKE" ] && [ ! -f "$DEST" ]
    check "read back: file still in Intake after Esc" $?
    ! grep -q -E '^(Numbers|Finder): ' "$LOG"
    check "Carry applied nothing" $?
fi

finish
