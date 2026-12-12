#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) ;;
    *) echo "usage: e2e/shell.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURES=$E2E_ROOT/crates/agent/tests/fixtures
TABLE_FIXTURE=$FIXTURES/numbers-orders.json
TEXT_FIXTURE=$FIXTURES/textedit-reminder.json
SHEET=Orders
TABLE=Orders
EMPTY="missing value"
SHIPPED_ROW="O-305, Alder Studio, Shipped, Sam, DHL"
O311_BEFORE="O-311, Fern Workshop, Packed, $EMPTY, UPS"
O311_AFTER="O-311, Fern Workshop, Shipped, Sam, UPS"
O312_BEFORE="O-312, $EMPTY, $EMPTY, $EMPTY, $EMPTY"
REMINDER=$(printf 'Hi Dana,\n\nA friendly reminder that invoice INV-2041 for 1,240.00 EUR was due on 3 December. Could you confirm when payment is scheduled?\n\nThanks,\nAlex')
TABLE_GHOST='^Showing ghost cell O-311 · Status'
TEXT_GHOST='^Showing ghost text for Body'
ITEM_X=
ITEM_Y=
ITEM_W=
ITEM_H=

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

reset_orders() {
    osascript > /dev/null 2>&1 <<OSA
tell application id "$NUMBERS_ID"
    activate
    tell front document to tell sheet "$SHEET" to tell table "$TABLE"
        set value of cell "C3" to "Packed"
        clear range "D3"
        set selection range to range "A1"
    end tell
end tell
OSA
}

row() { numbers_range "$SHEET" "$TABLE" "A$1:E$1"; }
textedit() { osascript -e "tell application id \"com.apple.TextEdit\" to $1" 2>&1; }
document_text() { textedit 'get text of front document' | tr -d '\r'; }
count_of() { grep -c -E "$1" "$LOG" 2>/dev/null; }

wait_count() {
    local pattern=$1 want=$2 limit=$3 start
    start=$(now)
    until [ "$(count_of "$pattern")" -ge "$want" ]; do
        app_running || return 1
        over "$start" "$limit" && return 1
        nap 0.1
    done
}

menu_path() { echo "menu bar item 1 of menu bar 1 of (first process whose unix id is $APP_PID)"; }
item_state() { system_events "get description of $(menu_path)"; }
system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }

menu_open() {
    local opened
    opened=$(count_of '^Menu opened$')
    click $((ITEM_X + ITEM_W / 2)) $((ITEM_Y + ITEM_H / 2))
    wait_count '^Menu opened$' $((opened + 1)) 5 || return 1
    nap 0.3
}

menu_names() { system_events "get name of every menu item of menu 1 of $(menu_path)"; }

menu_click() {
    local x y w h
    read -r x y w h <<< "$(system_events "get {position, size} of (first menu item of menu 1 of $(menu_path) whose name starts with \"$1\")" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
}

menu_close() { press esc; nap 0.3; }

submenu_names() {
    system_events "get name of every menu item of menu 1 of (first menu item of menu 1 of $(menu_path) whose name starts with \"$1\")"
}

crop() {
    local name=$1 x=$2 y=$3 w=$4 h=$5 src=$RUN_DIR/$1.png where display dx dy scale
    [ -f "$src" ] || return 0
    where=$("$E2E_INPUT" display $((x + w / 2)) $((y + h / 2))) || return 0
    read -r display dx dy scale <<< "$where"
    read -r h w y x <<< "$(awk -v s="$scale" -v x="$((x - dx))" -v y="$((y - dy))" -v w="$w" -v h="$h" \
        'BEGIN { if (x < 0) { w += x; x = 0 } if (y < 0) { h += y; y = 0 } printf "%d %d %d %d", h * s, w * s, y * s, x * s }')"
    sips -c "$h" "$w" --cropOffset "$y" "$x" "$src" --out "$RUN_DIR/$name-crop.png" > /dev/null 2>&1
}

shot_menu() {
    local x y w h
    shot "$1"
    read -r x y w h <<< "$(system_events "get {position, size} of menu 1 of $(menu_path)" | tr -d ',')"
    [ -n "${h:-}" ] || return 0
    crop "$1" $((x - 24)) $((ITEM_Y - 4)) $((w + 48)) $((y - ITEM_Y + h + 28))
}

e2e_start "shell-$MODE"
numbers_close_all
textedit 'close every document saving no' > /dev/null
record_start
app_start --scenarios "$TABLE_FIXTURE" "$TEXT_FIXTURE"

wait_for '^Status item at ' 15
line=$(grep -m1 '^Status item at ' "$LOG")
read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
[ -n "${ITEM_H:-}" ] && [ "$ITEM_H" -gt 0 ] && [ "$ITEM_X" -gt 0 ]
check "status item in the menu bar" $? "$line; AX $ITEM_X,$ITEM_Y ${ITEM_W}x$ITEM_H" || finish
wait_for '^Status: watching' 10
[ "$(item_state)" = "Carry: watching" ]
check "status item shows watching" $? "$(item_state)" || finish
nap 0.5
shot started
crop started $((ITEM_X - 120)) "$ITEM_Y" 280 "$ITEM_H"

orders_sheet
START=$(now)
wait_count "$TABLE_GHOST" 1 30
check "table offer shown" $? "$(grep -E 'Showing|Not due|Error' "$LOG" | tail -1)" || finish
info "offer latency" "sheet → ghost $(since "$START") s"
nap 1
shot table-ghost
[ "$(row 3)" = "$O311_BEFORE" ] && [ "$(row 4)" = "$O312_BEFORE" ]
check "table ghost changes nothing by itself" $?
press tab
KEY_TIME=$(now)
wait_count '^Verified in Numbers$' 1 20
check "Tab: receipt Verified in Numbers" $? "$(grep -E '^(Numbers|Verified|Check)' "$LOG" | tail -1)"
info "apply latency" "Tab → receipt $(since "$KEY_TIME") s"
[ "$(row 3)" = "$O311_AFTER" ] && [ "$(row 4)" = "$O312_BEFORE" ] && [ "$(row 2)" = "$SHIPPED_ROW" ]
check "read back: O-311 shipped, other rows untouched" $? "$(row 3) | $(row 4)"
wait_count '^Back to watching$' 1 10
app_running
check "shell still running after Tab" $?

menu_open
check "menu opens from the status item" $? "menu at $(system_events "get position of menu 1 of $(menu_path)")" || finish
NAMES=$(menu_names)
echo "$NAMES" | grep -q 'Verified in Numbers · just now'
check "Recent lists the table receipt" $? "$NAMES"
shot_menu menu-recent
menu_click 'Verified in Numbers'
nap 0.6
DETAILS=$(submenu_names 'Verified in Numbers')
echo "$DETAILS" | grep -q '✓ .*Numbers · '
check "Recent shows the receipt details" $? "$DETAILS"
shot receipt-details
crop receipt-details $((ITEM_X - 700)) "$ITEM_Y" 1000 360
menu_click 'Cursor colour'
nap 0.6
info "cursor colours" "$(submenu_names 'Cursor colour')"
shot colour-menu
crop colour-menu $((ITEM_X - 700)) "$ITEM_Y" 1000 460
menu_close
menu_close
nap 0.5

textedit 'make new document' > /dev/null
textedit 'activate' > /dev/null
START=$(now)
wait_count "$TEXT_GHOST" 1 30
check "text offer shown without a restart" $? "$(grep -E 'Showing|Not due|Error' "$LOG" | tail -1)" || finish
info "offer latency" "document → ghost $(since "$START") s"
nap 1
shot text-ghost
press esc
wait_count '^Dismissed$' 1 10
check "Esc dismissed the text offer" $?
nap 0.5
[ -z "$(document_text)" ]
check "read back: document still empty after Esc" $?

menu_open && menu_click 'Carry active'
wait_count '^Status: paused$' 1 5
[ "$(item_state)" = "Carry: paused" ]
check "Carry active off pauses" $? "$(item_state)" || finish
menu_open
[ -z "$(menu_names | grep 'Pause for 1 hour')" ] && menu_names | grep -q 'Carry active'
check "menu offers Carry active, not Pause for 1 hour, while paused" $? "$(menu_names)"
shot_menu paused
menu_close
GHOSTS=$(count_of "$TEXT_GHOST")
OFFERS=$(count_of '^Status: offer showing$')
AWAKE=$(count_of '^Status: (watching|offer showing)$')
osascript -e "tell application id \"$NUMBERS_ID\" to activate" > /dev/null
nap 1
textedit 'activate' > /dev/null
nap 6
[ "$(count_of "$TEXT_GHOST")" = "$GHOSTS" ] && [ "$(count_of '^Status: offer showing$')" = "$OFFERS" ]
check "paused: no offer after a fresh trigger" $? "$(count_of "$TEXT_GHOST") ghost lines"
menu_open && menu_click 'Carry active'
wait_count '^Status: (watching|offer showing)$' $((AWAKE + 1)) 5
check "Carry active on resumes" $?
wait_count "$TEXT_GHOST" $((GHOSTS + 1)) 30
check "offer returns after Resume" $?
nap 1
press tab
wait_count '^Verified in TextEdit$' 1 15
check "Tab: receipt Verified in TextEdit" $? "$(grep -E '^(TextEdit|Verified|Check)' "$LOG" | tail -1)"
nap 0.5
[ "$(document_text)" = "$REMINDER" ]
check "read back: document holds the reminder" $? "$(document_text | head -1)"

reset_orders
[ "$(row 3)" = "$O311_BEFORE" ]
check "sheet reset to its starting values" $? "$(row 3)"
wait_count "$TABLE_GHOST" 2 30
check "second table offer after a reset" $? "$(grep -E 'Showing|Not due|Error' "$LOG" | tail -1)"
nap 1
press esc
wait_count '^Dismissed$' 2 10
check "Esc dismissed the table offer" $?
nap 0.5
[ "$(row 3)" = "$O311_BEFORE" ] && [ "$(row 4)" = "$O312_BEFORE" ]
check "read back: rows unchanged after Esc" $? "$(row 3) | $(row 4)"
[ "$(count_of '^Numbers: ')" = 1 ] && [ "$(count_of '^TextEdit: ')" = 1 ]
check "only the two accepted offers wrote" $?

menu_open && menu_click 'Pause for 1 hour'
nap 0.5
menu_open
NAMES=$(menu_names)
[ "$(item_state)" = "Carry: paused" ] && echo "$NAMES" | grep -q 'Paused · resumes in 60 min'
check "Pause for 1 hour shows when it resumes" $? "$NAMES"
shot_menu paused-hour
menu_click 'Carry active'
wait_count "$TABLE_GHOST" 3 30
check "Resume looks again: the dismissed table offer returns" $? "$(item_state)"
nap 1
press esc
wait_count '^Dismissed$' 3 10
check "Esc dismissed it again" $?
nap 0.5
[ "$(item_state)" = "Carry: watching" ] && [ "$(row 3)" = "$O311_BEFORE" ]
check "back to watching, rows unchanged" $? "$(item_state); $(row 3)"

menu_open
NAMES=$(menu_names)
echo "$NAMES" | grep -q 'Verified in TextEdit' && echo "$NAMES" | grep -q 'Verified in Numbers'
check "Recent lists both receipts" $? "$NAMES"
menu_click 'Permissions'
wait_for '^Permissions window at ' 5
check "Permissions window opens" $? || finish
nap 1
TEXTS=$(system_events "get value of every static text of window \"Carry Permissions\" of (first process whose unix id is $APP_PID)")
grep -q '^Permission Accessibility: Granted$' "$LOG" && echo "$TEXTS" | grep -q 'Accessibility' && echo "$TEXTS" | grep -q '✓ Granted'
check "Permissions shows Accessibility granted" $? "$TEXTS"
for app in "System Events" Numbers TextEdit; do
    grep -q "^Permission Automation · $app: Granted$" "$LOG"
    check "Permissions shows Automation · $app granted" $? "$(grep "Automation · $app" "$LOG" | tail -1)"
done
info "permission states" "$(grep '^Permission ' "$LOG" | sed 's/^Permission //' | paste -sd ';' -)"
read -r PX PY PW PH <<< "$(system_events "get {position, size} of window \"Carry Permissions\" of (first process whose unix id is $APP_PID)" | tr -d ',')"
shot permissions
[ -n "${PH:-}" ] && crop permissions "$PX" "$PY" "$PW" "$PH"

menu_open && menu_click 'Quit Carry'
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
numbers_close_all
textedit 'close every document saving no' > /dev/null

finish
