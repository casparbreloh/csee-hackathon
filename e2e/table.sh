#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | all | esc) ;;
    *) echo "usage: e2e/table.sh tab|all|esc" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURE=$E2E_ROOT/crates/agent/tests/fixtures/numbers-orders.json
SHEET=Orders
TABLE=Orders
EMPTY="missing value"
SHIPPED_ROW="O-305, Alder Studio, Shipped, Sam, DHL"
O311_BEFORE="O-311, Fern Workshop, Packed, $EMPTY, UPS"
O311_AFTER="O-311, Fern Workshop, Shipped, Sam, UPS"
O312_BEFORE="O-312, $EMPTY, $EMPTY, $EMPTY, $EMPTY"
O312_AFTER="O-312, Linden Books, Shipped, Sam, DHL"

orders_sheet() {
    osascript > /dev/null 2>&1 <<OSA
tell application id "$NUMBERS_ID"
    activate
    set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
    set name of sheet 1 of book to "$SHEET"
    tell table 1 of sheet 1 of book
        set name to "$TABLE"
        set header column count to 0
        set column count to 5
        set row count to 4
        set height of every row to 40
        set width of every column to 150
        set font size of cell range to 15
        set sample to {{"Order", "Customer", "Status", "Owner", "Carrier"}, {"O-305", "Alder Studio", "Shipped", "Sam", "DHL"}, {"O-311", "Fern Workshop", "Packed", "", "UPS"}, {"O-312", "", "", "", ""}}
        repeat with r from 1 to 4
            repeat with c from 1 to 5
                set entry to item c of item r of sample
                if entry is not "" then set value of cell c of row r to entry
            end repeat
        end repeat
        set selection range to range "A1"
    end tell
end tell
OSA
}

row() { numbers_range "$SHEET" "$TABLE" "A$1:E$1"; }

e2e_start "table-$MODE"
numbers_close_all
orders_sheet
nap 1.5
[ "$(row 2)" = "$SHIPPED_ROW" ] && [ "$(row 3)" = "$O311_BEFORE" ] && [ "$(row 4)" = "$O312_BEFORE" ]
check "orders sheet created" $? "$(row 3) | $(row 4)" || finish
numbers_window
check "Numbers window found" $? "$WIN_X,$WIN_Y ${WIN_W}x$WIN_H" || finish
record_start
app_start --offer "$FIXTURE"
START=$(now)

wait_for '^Showing ghost cell O-311 · Status' 30
check "ghost cells offered" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tail -1)" || finish
info "offer latency" "launch → ghost $(since "$START") s"
nap 1
shot ghost
grep -q '^Showing ghost cell O-311 · Owner (guessed)' "$LOG"
check "guessed Owner is marked" $?
[ "$(grep -c '^Showing ghost cell O-312 · ' "$LOG")" = 4 ]
check "whole O-312 row previewed" $? "$(grep -c '^Showing ghost cell O-312' "$LOG") cells"
[ "$(row 3)" = "$O311_BEFORE" ] && [ "$(row 4)" = "$O312_BEFORE" ]
check "ghost changes nothing by itself" $?

KEY_TIME=$(now)
case $MODE in
    tab) press tab ;;
    esc) press esc ;;
    all) osascript -e 'tell application "System Events" to key code 36 using command down' > /dev/null 2>&1 ;;
esac
if [ "$MODE" = esc ]; then
    wait_for '^Dismissed$' 10
    check "Esc dismissed the offer" $?
else
    wait_for '^(Verified in Numbers|Both changes verified|Check )' 20
    check "accepted" $? "$(tail -1 "$LOG")"
    info "apply latency" "key → result $(since "$KEY_TIME") s"
    nap 0.15
    shot result
fi
app_finish 10
shot after

[ "$(row 2)" = "$SHIPPED_ROW" ]
check "row 2 untouched" $? "$(row 2)"
case $MODE in
    tab)
        grep -q '^Verified in Numbers$' "$LOG"
        check "receipt: Verified in Numbers" $?
        [ "$(grep -c '^Numbers: ' "$LOG")" = 1 ]
        check "Tab applied one row only" $? "$(grep '^Numbers: ' "$LOG" | tr '\n' ' ')"
        [ "$(row 3)" = "$O311_AFTER" ]
        check "read back: O-311 shipped, owner Sam" $? "$(row 3)"
        [ "$(row 4)" = "$O312_BEFORE" ]
        check "read back: O-312 still empty" $? "$(row 4)"
        ;;
    all)
        grep -q '^Both changes verified$' "$LOG"
        check "receipt: Both changes verified" $?
        [ "$(row 3)" = "$O311_AFTER" ]
        check "read back: O-311 shipped, owner Sam" $? "$(row 3)"
        [ "$(row 4)" = "$O312_AFTER" ]
        check "read back: O-312 filled" $? "$(row 4)"
        ;;
    esc)
        [ "$(row 3)" = "$O311_BEFORE" ] && [ "$(row 4)" = "$O312_BEFORE" ]
        check "read back: rows unchanged after Esc" $? "$(row 3) | $(row 4)"
        ! grep -q '^Numbers: ' "$LOG"
        check "Carry applied nothing" $?
        ;;
esac
numbers_close_all

finish
