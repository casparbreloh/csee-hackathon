#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | esc | stale) ;;
    *) echo "usage: e2e/stock.sh tab|esc|stale" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURE=$E2E_ROOT/crates/desktop/tests/fixtures/numbers-stock.json
SHEET=Warehouse
TABLE="Stock count"
EMPTY="missing value"
COUNTED_ROW="SKU-0398, Cedar shelf, C, C-07, Rio, Counted"
OTHER_ROW="SKU-0420, Brass hook, A, $EMPTY, $EMPTY, Pending"
TARGET_BEFORE="SKU-0417, Linen tote, C, $EMPTY, $EMPTY, Pending"
TARGET_AFTER="SKU-0417, Linen tote, C, C-12, Rio, Counted"
TARGET_STALE="SKU-0417, Linen tote, C, $EMPTY, $EMPTY, Recount"
ARCHIVE="SKU, Bin, SKU-0417, A-01"

stock_sheet() {
    osascript > /dev/null 2>&1 <<OSA
tell application id "$NUMBERS_ID"
    activate
    set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
    set name of sheet 1 of book to "$SHEET"
    tell table 1 of sheet 1 of book
        set name to "$TABLE"
        set header column count to 0
        set column count to 6
        set row count to 4
        set height of every row to 40
        set width of every column to 120
        set font size of cell range to 15
        set sample to {{"SKU", "Item", "Aisle", "Bin", "Counted by", "Status"}, {"SKU-0398", "Cedar shelf", "C", "C-07", "Rio", "Counted"}, {"SKU-0417", "Linen tote", "C", "", "", "Pending"}, {"SKU-0420", "Brass hook", "A", "", "", "Pending"}}
        repeat with r from 1 to 4
            repeat with c from 1 to 6
                set entry to item c of item r of sample
                if entry is not "" then set value of cell c of row r to entry
            end repeat
        end repeat
        set selection range to range "A1"
    end tell
    tell book to make new sheet
    set name of last sheet of book to "Archive"
    tell table 1 of sheet "Archive" of book
        set name to "Archive"
        set header column count to 0
        set column count to 2
        set row count to 2
        set value of cell 1 of row 1 to "SKU"
        set value of cell 2 of row 1 to "Bin"
        set value of cell 1 of row 2 to "SKU-0417"
        set value of cell 2 of row 2 to "A-01"
    end tell
    set active sheet of book to sheet 1 of book
end tell
OSA
}

row() { numbers_range "$SHEET" "$TABLE" "A$1:F$1"; }
archive() { numbers_range Archive Archive "A1:B2"; }

e2e_start "stock-$MODE"
numbers_close_all
stock_sheet
nap 1.5
[ "$(row 2)" = "$COUNTED_ROW" ] && [ "$(row 3)" = "$TARGET_BEFORE" ] && [ "$(row 4)" = "$OTHER_ROW" ] && [ "$(archive)" = "$ARCHIVE" ]
check "stock sheet and archive created" $? "$(row 3) | $(archive)" || finish
numbers_window
check "Numbers window found" $? "$WIN_X,$WIN_Y ${WIN_W}x$WIN_H" || finish
record_start
app_start --offer "$FIXTURE"
START=$(now)

wait_for '^Showing ghost cell SKU-0417 · Status' 30
check "ghost cells offered" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tail -1)" || finish
info "offer latency" "launch → ghost $(since "$START") s"
nap 1
shot ghost
[ "$(grep -c '^Showing ghost cell SKU-0417 · ' "$LOG")" = 3 ]
check "three cells previewed in one row" $? "$(grep -c '^Showing ghost cell SKU-0417' "$LOG") cells"
grep -q '^Showing ghost cell SKU-0417 · Counted by (guessed)' "$LOG"
check "guessed Counted by is marked" $?
[ "$(row 3)" = "$TARGET_BEFORE" ]
check "ghost changes nothing by itself" $?

if [ "$MODE" = stale ]; then
    numbers "tell front document to tell sheet \"$SHEET\" to tell table \"$TABLE\" to set value of cell \"F3\" to \"Recount\"" > /dev/null
    [ "$(row 3)" = "$TARGET_STALE" ]
    check "Status edited after the offer" $? "$(row 3)"
    osascript -e "tell application id \"$NUMBERS_ID\" to activate" > /dev/null 2>&1
    nap 0.5
fi

KEY_TIME=$(now)
case $MODE in
    tab | stale) press tab ;;
    esc) press esc ;;
esac
case $MODE in
    tab)
        wait_for '^(Verified in Numbers|Check )' 20
        check "accepted" $? "$(tail -1 "$LOG")"
        info "apply latency" "key → result $(since "$KEY_TIME") s"
        nap 0.5
        shot result
        ;;
    stale)
        wait_for '^Numbers: ' 20
        check "Tab after the edit was handled" $? "$(tail -1 "$LOG")"
        nap 0.5
        shot result
        ;;
    esc)
        wait_for '^Dismissed$' 10
        check "Esc dismissed the offer" $?
        ;;
esac
app_finish 10
shot after

[ "$(row 2)" = "$COUNTED_ROW" ] && [ "$(row 4)" = "$OTHER_ROW" ]
check "other rows untouched" $? "$(row 2) | $(row 4)"
[ "$(archive)" = "$ARCHIVE" ]
check "same key in another table untouched" $? "$(archive)"
case $MODE in
    tab)
        grep -q '^Numbers: .*Outcome(Verified)' "$LOG"
        check "Carry reports Numbers verified" $? "$(grep '^Numbers: ' "$LOG")"
        grep -q '^Verified in Numbers$' "$LOG"
        check "receipt: Verified in Numbers" $?
        [ "$(row 3)" = "$TARGET_AFTER" ]
        check "read back: SKU-0417 counted into C-12 by Rio" $? "$(row 3)"
        ;;
    stale)
        grep -q '^Numbers: .*Outcome(ContextChanged)' "$LOG"
        check "Carry reports the change as stale" $? "$(grep '^Numbers: ' "$LOG")"
        grep -q '^Something changed. Nothing was done.$' "$LOG"
        check "receipt: nothing was done" $?
        [ "$(row 3)" = "$TARGET_STALE" ]
        check "read back: only the outside edit, nothing written" $? "$(row 3)"
        ;;
    esc)
        [ "$(row 3)" = "$TARGET_BEFORE" ]
        check "read back: row unchanged after Esc" $? "$(row 3)"
        ! grep -q '^Numbers: ' "$LOG"
        check "Carry applied nothing" $?
        ;;
esac
numbers_close_all

finish
