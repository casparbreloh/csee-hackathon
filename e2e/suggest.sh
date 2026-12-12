#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    cells-tab | cells-esc | cells-stale | cells-edited | text-tab | text-esc | text-stale) ;;
    *) echo "usage: e2e/suggest.sh cells-tab|cells-esc|cells-stale|cells-edited|text-tab|text-esc|text-stale" >&2; exit 2 ;;
esac
KIND=${MODE%-*}
ACTION=${MODE#*-}

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

EMPTY="missing value"
REMINDER="Friendly reminder: this invoice is overdue. Could you confirm when payment is scheduled?"

orders_sheet() {
    osascript > /dev/null 2>&1 <<OSA
tell application id "$NUMBERS_ID"
    activate
    set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
    set name of sheet 1 of book to "Orders"
    tell table 1 of sheet 1 of book
        set name to "Orders"
        set header column count to 0
        set column count to 3
        set row count to 4
        set sample to {{"Order", "Status", "Carrier"}, {"O-305", "Shipped", "DHL"}, {"O-306", "Ready", "Pickup"}, {"O-311", "Packed", "DHL"}}
        repeat with r from 1 to 4
            repeat with c from 1 to 3
                set value of cell c of row r to item c of item r of sample
            end repeat
        end repeat
        set selection range to range "A1"
    end tell
end tell
OSA
}

row() { numbers_range Orders Orders "A$1:C$1"; }
textedit() { osascript -e "tell application \"TextEdit\" to $1" 2>&1; }
document_text() { textedit 'get text of front document' | tr -d '\r'; }

state() {
    case $KIND in
        cells) echo "$(row 2) | $(row 3) | $(row 4)" ;;
        text) document_text ;;
    esac
}

e2e_start "suggest-$MODE"
ROUTINE=$RUN_DIR/routine.json
case $KIND in
    cells) cp "$E2E_ROOT/crates/agent/tests/fixtures/routine-numbers.json" "$ROUTINE" ;;
    text) cp "$E2E_ROOT/crates/agent/tests/fixtures/routine-textedit.json" "$ROUTINE" ;;
esac
case $KIND in
    cells)
        numbers_close_all
        orders_sheet
        nap 1.5
        BEFORE="O-305, Shipped, DHL | O-306, Ready, Pickup | O-311, Packed, DHL"
        AFTER="O-305, Shipped, DHL | O-306, Ready, Pickup | O-311, Shipped, DHL"
        APP=Numbers
        ;;
    text)
        textedit 'close every document saving no' > /dev/null
        textedit 'make new document' > /dev/null
        textedit 'activate' > /dev/null
        nap 1
        BEFORE=""
        AFTER=$REMINDER
        APP=TextEdit
        ;;
esac
[ "$(state)" = "$BEFORE" ]
check "$KIND sample ready" $? "$(state)" || finish
[ "$KIND" = cells ] && numbers_window
record_start
app_start --suggest "$ROUTINE"
START=$(now)

wait_for '^Offer · ' 30
check "marker offered" $? "$(grep -E 'Offer|quiet|Error|Open' "$LOG" | head -2 | tr '\n' ' ')" || finish
info "offer latency" "launch → marker $(since "$START") s"
nap 1
shot marker
[ "$(state)" = "$BEFORE" ]
check "marker changes nothing by itself" $?

case $ACTION in
    stale)
        sed -i '' 's/"session":"[^"]*"/"session":"Moved on"/' "$ROUTINE"
        check "snapshot changed after the marker" 0
        ;;
    edited)
        numbers 'tell front document to tell sheet "Orders" to tell table "Orders" to set value of cell "B4" to "Held"' > /dev/null
        BEFORE="O-305, Shipped, DHL | O-306, Ready, Pickup | O-311, Held, DHL"
        nap 0.5
        [ "$(state)" = "$BEFORE" ]
        check "cell edited in Numbers after the marker" $? "$(state)"
        ;;
esac

KEY_TIME=$(now)
case $ACTION in
    esc) press esc ;;
    *) press tab ;;
esac
case $ACTION in
    esc)
        wait_for '^Dismissed$' 10
        check "Esc dismissed the offer" $?
        ;;
    tab)
        wait_for "^Verified in $APP\$|^Check |^Something" 20
        check "Tab produced a receipt" $? "$(tail -1 "$LOG")"
        info "apply latency" "Tab → receipt $(since "$KEY_TIME") s"
        grep -q "^$APP: .*Outcome(Verified)" "$LOG"
        check "Carry reports $APP verified" $? "$(grep "^$APP: " "$LOG")"
        grep -q "^Verified in $APP\$" "$LOG"
        check "receipt: Verified in $APP" $?
        ;;
    stale | edited)
        wait_for '^Something changed\. Nothing was done\.$' 20
        check "receipt: Something changed. Nothing was done." $? "$(tail -1 "$LOG")"
        ;;
esac
nap 0.15
shot result
app_finish 10
shot after

case $ACTION in
    tab)
        [ "$(state)" = "$AFTER" ]
        check "read back: $APP holds the accepted change" $? "$(state | head -1)"
        ;;
    *)
        [ "$(state)" = "$BEFORE" ]
        check "read back: $APP unchanged" $? "$(state | head -1)"
        ;;
esac
case $ACTION in
    esc | stale)
        ! grep -q "^$APP: " "$LOG"
        check "Carry ran no step" $? "$(grep "^$APP: " "$LOG")"
        ;;
    edited)
        grep -q "^$APP: .*Outcome(ContextChanged)" "$LOG"
        check "adapter precheck caught the edit" $? "$(grep "^$APP: " "$LOG")"
        ;;
esac
case $KIND in
    cells) numbers_close_all ;;
    text) textedit 'close every document saving no' > /dev/null ;;
esac

finish
