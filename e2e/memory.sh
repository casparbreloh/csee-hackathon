#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) export CARRY_TALK_MODEL=0 ;;
    *) echo "usage: e2e/memory.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

DEMO=$HOME/Documents/carry-memory
INTAKE=Intake
BOOK="Carry Memory Requests"
TABLE="Lantern requests"
RULE_RENEWAL="Category Renewal → Queue Purchasing"
RULE_VENDOR="Category New vendor → Queue Vendor review"
ITEM_X=
ITEM_Y=
ITEM_W=
ITEM_H=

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

MARK=0
mark() { MARK=$(wc -l < "$LOG"); }

wait_next() {
    local pattern=$1 limit=$2 start
    start=$(now)
    until tail -n +$((MARK + 1)) "$LOG" | grep -q -E "$pattern"; do
        app_running || return 1
        over "$start" "$limit" && return 1
        nap 0.1
    done
}

quiet_next() {
    nap "$1"
    ! tail -n +$((MARK + 1)) "$LOG" | grep -q '^Offer shown'
}

system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }
menu_path() { echo "menu bar item 1 of menu bar 1 of (first process whose unix id is $APP_PID)"; }

menu_open() {
    local opened
    opened=$(count_of '^Menu opened$')
    click $((ITEM_X + ITEM_W / 2)) $((ITEM_Y + ITEM_H / 2))
    wait_count '^Menu opened$' $((opened + 1)) 5 || return 1
    nap 0.3
}

menu_click() {
    local x y w h
    read -r x y w h <<< "$(system_events "get {position, size} of (first menu item of menu 1 of $(menu_path) whose name starts with \"$1\")" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
}

submenu() { echo "menu 1 of (first menu item of menu 1 of $(menu_path) whose name starts with \"$1\")"; }

submenu_click() {
    local x y w h
    read -r x y w h <<< "$(system_events "get {position, size} of (first menu item of $(submenu "$1") whose name starts with \"$2\")" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
}

table() { echo "tell front document to tell active sheet to tell table \"$TABLE\""; }
queue() { numbers "$(table) to get value of cell \"D$1\""; }
empty() { [ "$(queue "$1")" = "missing value" ]; }
writes() { count_of '^(Numbers|Finder): '; }

select_range() {
    numbers 'activate' > /dev/null
    nap 0.6
    local picked
    for _ in 1 2 3; do
        numbers "$(table) to set selection range to range \"$1\"" > /dev/null
        nap 0.8
        picked=$(numbers "$(table) to get name of selection range")
        [ "$picked" = "$1:$1" ] || [ "$picked" = "$1" ] && return 0
    done
    info "could not select $1" "$picked"
    return 1
}

fill_cell() {
    "$E2E_INPUT" type "$1"
    nap 0.3
    "$E2E_INPUT" return
    nap 1
}

typed_cell() {
    local row=$1 value=$2
    for _ in 1 2; do
        select_range "D$row" && fill_cell "$value"
        [ "$(queue "$row")" = "$value" ] && return 0
        info "retyping D$row" "$(queue "$row")"
    done
    return 1
}

tap() { "$E2E_INPUT" hold ropt 0.06; }

island_shot() {
    local x y w h
    read -r x y w h <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
    [ -n "${h:-}" ] || return 0
    nap 0.4
    screencapture -x -R "$((x - 40)),$((y > 8 ? y - 8 : 0)),$((w + 80)),$((h + 40))" "$RUN_DIR/island-$1.png"
}

region_shot() {
    screencapture -x -R "$2,$3,$4,$5" "$RUN_DIR/$1.png"
}

ask() {
    mark
    tap
    wait_next '^Island: chat$' 5 || return 1
    nap 0.3
    "$E2E_INPUT" type "$1"
    nap 0.3
    mark
    press return
}

memory_has() { [ -f "$CARRY_MEMORY" ] && grep -q "$1" "$CARRY_MEMORY"; }

start_carry() {
    cat "$LOG" >> "$RUN_DIR/carry-all.log" 2>/dev/null
    app_start --shell --live "$CONFIG"
    wait_for '^Status item at ' 15 || return 1
    read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
    wait_for '^Status: watching' 10
}

quit_carry() {
    menu_open && menu_click 'Quit Carry'
    wait_for '^Quit$' 5
    check "$1: Quit from the menu" $?
    app_finish 10
}

e2e_start "memory-$MODE"
SPEECH=$RUN_DIR/transcript.txt
export CARRY_SPEECH_TRANSCRIPT=$SPEECH
info "speech" "transcript seam"
info "memory" "$CARRY_MEMORY"
CONFIG=$RUN_DIR/learn-only.json
printf '{ "learn": true }\n' > "$CONFIG"
rm -f "$CARRY_MEMORY"
numbers_close_all
osascript -e 'tell application "Finder" to close (every Finder window whose name is "Intake" or name is "Vendor review")' > /dev/null 2>&1
rm -rf "$DEMO"
mkdir -p "$DEMO/$INTAKE" "$DEMO/Vendor review" "$DEMO/Purchasing"
for id in L-601 L-602 L-603; do
    printf 'Fictional lantern request %s.\n' "$id" > "$DEMO/$INTAKE/$id.txt"
done
cat > "$DEMO/$BOOK.csv" <<'CSV'
Request,Maker,Category,Queue
L-500,Moth & Wick,New vendor,Vendor review
L-501,Paper Heron,New vendor,
L-502,Quill Lane,Renewal,
L-503,Tallow Bay,New vendor,
L-504,Ember Row,Renewal,
L-505,Cinder Loft,Renewal,
L-506,Lumen Dock,New vendor,
L-507,Wax Harbor,New vendor,
CSV
open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" = 1 ] && break; nap 1; done
nap 1
numbers "tell front document to set name of table 1 of active sheet to \"$TABLE\"" > /dev/null
numbers "$(table) to set selection range to range \"A1\"" > /dev/null
[ "$(numbers "$(table) to get value of cell \"A9\"")" = L-507 ] && empty 9
check "Numbers shows the fictional requests" $? || finish
numbers_window

export CARRY_FILE_ROOT=$DEMO
start_carry
check "Carry starts with an empty memory" $? || finish
grep -q '^Memory: 0 rules$' "$LOG" && grep -q '^Learning from repeated edits$' "$LOG"
check "the live shell learns and remembers" $? "$(grep -E '^(Memory|Learning)' "$LOG" | paste -sd ';' -)"
nap 2

echo "== (a) a correction on a Renewal row becomes a rule"
typed_cell 3 "Vendor review"
wait_count '^Learn: recorded cells edit in Numbers' 1 10
check "(a) the first Queue edit by hand is recorded" $? "$(grep '^Learn' "$LOG" | tail -1)" || finish
select_range D5
mark
fill_cell "Vendor review"
wait_next '^Offer shown: 1 changes' 15
check "(a) after two edits, Return lands on the Renewal row L-504 and Carry suggests a queue" $? "$(grep -E '^(Learn|Offer|Carry)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep '"row":"L-504"' | grep -q '"value":"Vendor review"'
check "(a) the learned suggestion for L-504 is Vendor review" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
printf '%s' "no, Purchasing" > "$SPEECH"
mark
"$E2E_INPUT" hold tab 1.6
wait_next '^Corrected$' 20
check "(a) holding Tab corrects the suggestion" $? "$(grep -E '^(Heard|Talk|Corrected|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
wait_next '^Offer change: .*"row":"L-504".*"value":"Purchasing"' 10
check "(a) the ghost now says Purchasing" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
empty 6 && ! memory_has Renewal
check "(a) nothing written or remembered before Tab" $?
mark
press tab
wait_next '^Verified in Numbers$' 20
check "(a) Tab verifies the correction" $? "$(grep -E 'Verified|Something|Couldn' "$LOG" | tail -1)"
wait_next "^Memory: remembered $RULE_RENEWAL · Correct$" 5
check "(a) the correction becomes a rule" $? "$(grep '^Memory' "$LOG" | tail -1)"
[ "$(queue 6)" = Purchasing ] && memory_has '"source": "correct"' && memory_has '"value": "Renewal"'
check "(a) read back: L-504 Purchasing and the rule is in the memory file" $? "$(queue 6)"
wait_count '^Back to watching$' 1 10
mark
select_range D4
wait_next '^Offer shown: 1 changes' 15
check "(a) a different Renewal row is offered" $? "$(grep -E '^(Offer|Carry)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep '"row":"L-502"' | grep -q '"column":"Queue","value":"Purchasing"'
check "(a) L-502 is offered Purchasing from memory" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
empty 4
check "(a) the remembered offer writes nothing by itself" $?
mark
press tab
wait_next '^Verified in Numbers$' 20
check "(a) Tab verifies L-502" $?
[ "$(queue 4)" = Purchasing ] && grep -q '"uses": 1' "$CARRY_MEMORY"
check "(a) read back: L-502 Purchasing and one use counted" $? "$(queue 4)"
wait_count '^Back to watching$' 2 10
quit_carry "(a)"

echo "== (b) restart: the rule survives"
start_carry
check "(b) Carry restarts" $? || finish
grep -q '^Memory: 1 rules$' "$LOG"
check "(b) the restart loads one rule" $? "$(grep '^Memory' "$LOG" | head -1)"
nap 2
mark
select_range D7
wait_next '^Offer shown: 1 changes' 15
check "(b) after the restart the next Renewal row is offered" $? "$(grep -E '^(Offer|Carry)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep '"row":"L-505"' | grep -q '"value":"Purchasing"'
check "(b) L-505 is offered Purchasing" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
mark
press tab
wait_next '^Verified in Numbers$' 20
check "(b) Tab verifies L-505" $?
[ "$(queue 7)" = Purchasing ]
check "(b) read back: L-505 Purchasing" $? "$(queue 7)"
wait_count '^Back to watching$' 1 10

echo "== (c) remember by typing, confirm with Tab"
select_range D8
nap 2
mark
ask "remember: new vendors go to Vendor review"
wait_next '^Island: answer · Remember this rule$' 15
check "(c) the island shows the parsed rule" $? "$(grep -E '^(Chat|Talk|Island|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
wait_next '^Remember shown: ' 5
island_shot remember
! memory_has 'New vendor'
check "(c) nothing is remembered before Tab" $?
mark
press tab
wait_next "^Remembered: $RULE_VENDOR$" 10
check "(c) Tab confirms the rule" $? "$(grep -E '^(Remember|Carry)' "$LOG" | tail -2 | paste -sd ';' -)"
wait_next '^Island: done · ✓ Carry remembers$' 5
check "(c) the island says Carry remembers" $?
island_shot remembered
memory_has '"source": "explicit"' && memory_has '"value": "New vendor"' && empty 8
check "(c) the rule is in the memory file and no cell changed" $? "$(queue 8)"
wait_count '^Back to watching$' 2 10
mark
select_range D9
wait_next '^Offer shown: 1 changes' 15
check "(c) a New vendor row gets the offer" $? "$(grep -E '^(Offer|Carry)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep '"row":"L-507"' | grep -q '"value":"Vendor review"'
check "(c) L-507 is offered Vendor review" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
mark
press esc
wait_next '^Dismissed$' 10
nap 0.5
empty 9
check "(c) Esc on the remembered offer writes nothing" $? "$(queue 9)"
wait_count '^Back to watching$' 3 10

echo "== (d) forget: the island lists rules, the menu forgets one"
ask "what do you remember?"
wait_next '^Island: question · Carry remembers · pick one to forget · 3 choices$' 10
check "(d) the island lists two rules and Forget all" $? "$(grep '^Island' "$LOG" | tail -1)"
island_shot remembers
mark
press esc
wait_next '^Island: (watching|paused|hover)$' 5
menu_open
check "(d) the menu opens" $? || finish
menu_click 'Carry remembers'
nap 0.8
NAMES=$(system_events "get name of every menu item of $(submenu 'Carry remembers')")
echo "$NAMES" | grep -q "✕ $RULE_RENEWAL" && echo "$NAMES" | grep -q "✕ $RULE_VENDOR" && echo "$NAMES" | grep -q 'Forget all'
check "(d) the menu lists both rules with ✕ and Forget all" $? "$NAMES"
read -r SX SY SW SH <<< "$(system_events "get {position, size} of $(submenu 'Carry remembers')" | tr -d ',')"
read -r MX MY MW MH <<< "$(system_events "get {position, size} of menu 1 of $(menu_path)" | tr -d ',')"
if [ -n "${SH:-}" ] && [ -n "${MH:-}" ]; then
    LEFT=$((SX < MX ? SX : MX))
    RIGHT=$((SX + SW > MX + MW ? SX + SW : MX + MW))
    region_shot menu-remembers $((LEFT - 12)) $((ITEM_Y - 4)) $((RIGHT - LEFT + 24)) $((MY + MH - ITEM_Y + 16))
fi
mark
submenu_click 'Carry remembers' "✕ $RULE_VENDOR"
wait_next '^Memory: forgot · 1 rules left$' 5
check "(d) ✕ forgets the New vendor rule" $? "$(grep '^Memory' "$LOG" | tail -1)"
! memory_has 'New vendor' && memory_has 'Renewal'
check "(d) the memory file keeps only the Renewal rule" $?
nap 1
mark
select_range D8
quiet_next 5
check "(d) a New vendor row is no longer offered" $? "$(tail -n +$((MARK + 1)) "$LOG" | grep -E '^(Offer|Carry)' | tail -1)"
empty 8
check "(d) read back: L-506 untouched" $?

echo "== (e) move two selected Finder files by typing"
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'activate' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' \
    -e 'set bounds of front window to {520, 220, 1240, 620}' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'activate' \
    -e 'set here to folder (POSIX file dir as alias)' \
    -e 'select {file "L-601.txt" of here, file "L-602.txt" of here}' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
PICKED=$(osascript -e 'tell application "Finder"' -e 'set out to {}' -e 'repeat with picked in (get selection as alias list)' \
    -e 'set end of out to name of (info for picked)' -e 'end repeat' -e 'return out' -e 'end tell' 2>&1)
[ "$PICKED" = "L-601.txt, L-602.txt" ]
check "(e) two files are selected in Finder" $? "$PICKED"
WRITES=$(writes)
ask "move these to Vendor review"
wait_next '^Offer shown: 2 changes' 15
check "(e) the request offers two file moves" $? "$(grep -E '^(Chat|Talk|Offer shown|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -2 | grep -c '"from":"Intake","to":"Vendor review"' | grep -q 2 \
    && grep '^Offer change: ' "$LOG" | tail -2 | grep -q '"name":"L-601.txt"' \
    && grep '^Offer change: ' "$LOG" | tail -2 | grep -q '"name":"L-602.txt"'
check "(e) the moves are L-601 and L-602 from Intake to Vendor review" $? "$(grep '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)"
wait_next '^Island: answer · Move 2 files to Vendor review$' 5
check "(e) the island answers Move 2 files to Vendor review" $?
island_shot files-answer
read -r FX FY FW FH <<< "$(system_events 'tell process "Finder" to get {position, size} of front window' | tr -d ',')"
[ -n "${FH:-}" ] && region_shot files-before "$FX" "$FY" "$FW" "$FH"
[ -f "$DEMO/$INTAKE/L-601.txt" ] && [ -f "$DEMO/$INTAKE/L-602.txt" ]
check "(e) nothing moved before Tab" $?
mark
press tab
wait_next '^Both changes verified$' 20
check "(e) Tab verifies both moves" $? "$(grep -E 'verified|Something|Couldn' "$LOG" | tail -1)"
nap 3
[ -n "${FH:-}" ] && region_shot files-after "$FX" "$FY" "$FW" "$FH"
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' \
    -e 'set bounds of front window to {560, 260, 1280, 660}' -e 'end tell' -e 'end run' "$DEMO/Vendor review" > /dev/null 2>&1
nap 2
read -r VX VY VW VH <<< "$(system_events 'tell process "Finder" to get {position, size} of front window' | tr -d ',')"
[ -n "${VH:-}" ] && region_shot files-vendor-review "$VX" "$VY" "$VW" "$VH"
[ -f "$DEMO/Vendor review/L-601.txt" ] && [ -f "$DEMO/Vendor review/L-602.txt" ] \
    && [ ! -f "$DEMO/$INTAKE/L-601.txt" ] && [ ! -f "$DEMO/$INTAKE/L-602.txt" ] && [ -f "$DEMO/$INTAKE/L-603.txt" ]
check "(e) read back: both moved, the unselected L-603 stays" $? "$(ls "$DEMO/$INTAKE" | paste -sd, -) | $(ls "$DEMO/Vendor review" | paste -sd, -)"
grep -q 'Fictional lantern request L-601.' "$DEMO/Vendor review/L-601.txt"
check "(e) read back: the moved content is intact" $?
[ "$(writes)" = $((WRITES + 2)) ]
check "(e) only the two accepted moves wrote" $? "$(writes) writes"

quit_carry "(e)"
cat "$LOG" >> "$RUN_DIR/carry-all.log"
numbers_close_all
osascript -e 'tell application "Finder" to close (every Finder window whose name is "Intake" or name is "Vendor review")' > /dev/null 2>&1

finish
