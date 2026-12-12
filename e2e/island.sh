#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) unset CARRY_TALK_MODEL ;;
    *) echo "usage: e2e/island.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/crates/desktop/live/purchase.json
DEMO=$HOME/Documents/carry-island
INTAKE="Carry Observation Intake"
BOOK="Carry Observation Requests"
TABLE="Purchase requests"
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

system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }
menu_path() { echo "menu bar item 1 of menu bar 1 of (first process whose unix id is $APP_PID)"; }
item_state() { system_events "get description of $(menu_path)"; }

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

table() { echo "tell front document to tell active sheet to tell table \"$TABLE\""; }
queue() { numbers "$(table) to get value of cell \"D$1\""; }
empty() { [ "$(queue "$1")" = "missing value" ]; }

select_range() {
    numbers 'activate' > /dev/null
    nap 0.6
    numbers "$(table) to set selection range to range \"$1\"" > /dev/null
    nap 0.6
}

select_file() {
    osascript -e 'on run {dir, name}' -e 'tell application "Finder"' -e 'activate' \
        -e 'select file name of folder (POSIX file dir as alias)' -e 'end tell' -e 'end run' \
        "$DEMO/$INTAKE" "$1" > /dev/null 2>&1
    nap 0.6
}

tap() { "$E2E_INPUT" hold ropt 0.06; }

island_shot() {
    local x y w h
    read -r x y w h <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
    [ -n "${h:-}" ] || return 0
    nap 0.4
    screencapture -x -R "$((x - 40)),$((y - 8)),$((w + 80)),$((h + 40))" "$RUN_DIR/island-$1.png"
}

table_shot() {
    numbers_window || return 0
    screencapture -x -R "$WIN_X,$WIN_Y,$WIN_W,$WIN_H" "$RUN_DIR/$1.png"
}

writes() { count_of '^Numbers: '; }

open_chat() {
    mark
    tap
    wait_next '^Island: chat$' 5
}

ask() {
    open_chat || return 1
    nap 0.3
    "$E2E_INPUT" type "$1"
    nap 0.3
    [ -n "${2:-}" ] && island_shot "$2"
    press return
}

spot() { grep -E "^Draw: $1 · Queue at " "$LOG" | tail -1 | sed -E 's/.* at //'; }

e2e_start "island-$MODE"
SPEECH=$RUN_DIR/transcript.txt
export CARRY_SPEECH_TRANSCRIPT=$SPEECH
info "speech" "transcript seam"
numbers_close_all
osascript -e "tell application \"Finder\" to close (every Finder window whose name contains \"Carry Observation\")" > /dev/null 2>&1
rm -rf "$DEMO"
mkdir -p "$DEMO/$INTAKE" "$DEMO/Vendor review" "$DEMO/Purchasing"
for id in P-105 P-106; do
    printf 'Fictional purchase request %s.\n' "$id" > "$DEMO/$INTAKE/$id.txt"
done
cat > "$DEMO/$BOOK.csv" <<'CSV'
Request,Supplier,Category,Queue
P-100,Atlas Paper,New vendor,Vendor review
P-101,Studio West,Renewal,Purchasing
P-103,Beacon Labs,New vendor,Vendor review
P-104,Northstar Print,New vendor,
P-105,Harbor Ink,Renewal,
P-106,Kestrel Lamps,New vendor,
P-107,Juniper Desks,New vendor,
P-108,Quill Lane,New vendor,
P-109,Paper Heron,Renewal,
P-110,Moss Ink,Renewal,
CSV
open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" = 1 ] && break; nap 1; done
numbers "tell front document to set name of table 1 of active sheet to \"$TABLE\"" > /dev/null
numbers "$(table) to set selection range to range \"A1\"" > /dev/null
[ "$(numbers "$(table) to get value of cell \"A8\"")" = P-107 ] && empty 8
check "Numbers shows the fictional requests" $? || finish
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
numbers_window

export CARRY_FILE_ROOT=$DEMO
if [ "${E2E_DRAW:-0}" = 1 ]; then
    defaults write carry-desktop CarryDraw -bool true
else
    defaults delete carry-desktop CarryDraw > /dev/null 2>&1
fi
app_start --shell --live "$CONFIG"
wait_for '^Status item at ' 15
read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
[ -n "${ITEM_H:-}" ] && [ "$ITEM_H" -gt 0 ]
check "status item in the menu bar" $? || finish
wait_for '^Island: compact · Carry · watching$' 10
check "the compact island shows Carry · watching" $? "$(grep -m1 '^Island frame' "$LOG")"
read -r IX IY IW IH <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
SCREEN_W=$(osascript -e 'tell application "Finder" to get item 3 of (get bounds of window of desktop)')
[ $((IX + IW / 2)) -ge $((SCREEN_W / 2 - 1)) ] && [ $((IX + IW / 2)) -le $((SCREEN_W / 2 + 1)) ] && [ "$IY" -ge 20 ] && [ "$IY" -le 40 ]
check "no notch: the island sits top-centre under the menu bar" $? "x $IX y $IY w $IW · screen $SCREEN_W"
island_shot compact

# (a) Carry active off: nothing offered; the island still opens
menu_open && menu_click 'Carry active'
wait_count '^Carry active: off$' 1 5 && wait_count '^Status: paused$' 1 5
[ "$(item_state)" = "Carry: paused" ]
check "Carry active off pauses" $? "$(item_state)" || finish
wait_count '^Island: compact · Carry · paused$' 1 5
check "the island says Carry · paused" $?
island_shot paused
OFFERS=$(count_of '^Offer shown')
select_file P-105.txt
select_range A6
nap 5
[ "$(count_of '^Trigger: ')" = 0 ] && [ "$(count_of '^Offer shown')" = "$OFFERS" ]
check "inactive: no trigger and no offer" $? "$(grep -E '^(Trigger|Offer)' "$LOG" | tail -1)"
open_chat
check "inactive: a tap of right ⌥ still opens the island" $?
island_shot chat-paused
[ "$(frontmost_bundle)" = "$NUMBERS_ID" ]
check "the island does not take the front app" $? "$(frontmost_bundle)"
mark
press esc
wait_next '^Island: compact · Carry · paused$' 5
check "Esc closes the chat" $?
menu_open && menu_click 'Carry active'
wait_count '^Carry active: on$' 1 5 && wait_count '^Status: watching$' 2 5
check "Carry active on resumes" $? "$(item_state)"
nap 2
select_file P-106.txt
select_file P-105.txt
select_range A1
select_range A6
wait_count '^Trigger: ' 1 10
wait_count '^Offer shown: ' $((OFFERS + 1)) 15
check "active again: the workflow offer appears" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
[ "$(count_of '^Island: answer')" = 0 ]
check "a workflow offer keeps to the marker, not the island" $?
press esc
wait_count '^Dismissed$' 1 10
nap 0.5
empty 6 && [ -f "$DEMO/$INTAKE/P-105.txt" ]
check "read back: the dismissed workflow offer wrote nothing" $? "$(queue 6)"

# (b) chat with rows selected: answer in the island, ghosts in Numbers, Tab applies
select_range D5:D7
WRITES=$(writes)
ask "set these to Vendor review" chat
wait_next '^Offer shown: 3 changes' 15
check "chat: the request offers three changes" $? "$(grep -E '^(Chat|Talk|Offer shown|Carry)' "$LOG" | tail -3)" || finish
wait_count '^Island: answer · Set 3 rows to Vendor review$' 1 5
check "chat: the island answers Set 3 rows to Vendor review" $?
island_shot answer
table_shot chat-ghosts
[ "$(frontmost_bundle)" = "$NUMBERS_ID" ] && empty 5 && empty 6 && empty 7
check "chat: focus is back in Numbers and nothing is written yet" $? "$(frontmost_bundle)"
mark
press tab
wait_next '^All 3 changes verified$' 20
check "Tab applies all three" $? "$(grep -E 'verified|Something|Couldn' "$LOG" | tail -1)"
wait_count '^Island: done · ✓ ' 1 5
check "the island shows done" $?
island_shot done
[ "$(queue 5)" = "Vendor review" ] && [ "$(queue 6)" = "Vendor review" ] && [ "$(queue 7)" = "Vendor review" ]
check "read back: P-104 to P-106 are in Vendor review" $? "$(queue 5); $(queue 6); $(queue 7)"
wait_next '^Island: collapsed$' 6
check "done collapses to compact" $?
wait_count '^Back to watching$' 2 10
select_range B3
"$E2E_INPUT" type "Studio West Ltd"
press return
nap 0.8
[ "$(numbers "$(table) to get value of cell \"B3\"")" = "Studio West Ltd" ]
check "after the chat, typing reaches Numbers, not the island" $? "$(numbers "$(table) to get value of cell \"B3\"")"

# (c) a clarification question; choosing continues
select_range B8:D9
ask "set these to Hold"
wait_next '^Question: Which column gets Hold\? · Supplier \| Category \| Queue$' 10
check "question: Which column gets Hold?" $? "$(grep -E '^(Question|Talk|Carry)' "$LOG" | tail -2)"
wait_count '^Island: question' 1 5
island_shot question
mark
"$E2E_INPUT" key 20
wait_next '^Chose: Queue$' 5
check "pressing 3 chooses Queue" $?
wait_next '^Offer shown: 2 changes' 15
grep '^Offer change: ' "$LOG" | tail -2 | grep -c '"column":"Queue","value":"Hold"' | grep -q 2
check "the choice continues: Hold ghosts in Queue for P-107 and P-108" $? "$(grep '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)"
wait_count '^Island: answer · Set 2 rows to Hold$' 1 5
check "the island answers Set 2 rows to Hold" $?
mark
press esc
wait_next '^Dismissed$' 10
nap 0.5
empty 8 && empty 9
check "read back: Esc after the answer wrote nothing" $? "$(queue 8); $(queue 9)"

# (d) draw is hidden unless the CarryDraw default turns it on (E2E_DRAW=1)
WRITES=$(writes)
if [ "${E2E_DRAW:-0}" = 1 ]; then
    select_range A1
    mark
    menu_open && menu_click 'Draw mode'
    wait_next '^Draw: on$' 5
    wait_for '^Draw: P-109 · Queue at ' 10
    check "draw mode maps the table under the overlay" $? "$(grep -m1 '^Draw: .* elements' "$LOG")"
    read -r X1 Y1 W1 H1 <<< "$(spot P-108)"
    read -r X3 Y3 W3 H3 <<< "$(spot P-110)"
    L=$(awk -v x="$X1" 'BEGIN { printf "%d", x - 14 }')
    R=$(awk -v x="$X1" -v w="$W1" 'BEGIN { printf "%d", x + w + 14 }')
    T=$(awk -v y="$Y1" 'BEGIN { printf "%d", y - 8 }')
    B=$(awk -v y="$Y3" -v h="$H3" 'BEGIN { printf "%d", y + h + 8 }')
    M=$(((L + R) / 2))
    mark
    "$E2E_INPUT" drag "$M,$T" "$R,$T" "$R,$B" "$L,$B" "$L,$T" "$((M - 10)),$((T + 2))"
    wait_next '^Draw: stroke marked 3 new · 3 marked$' 5
    check "a ring marks three Queue cells" $? "$(grep '^Draw: stroke' "$LOG" | tail -1)"
    island_shot drawing
    screencapture -x -R "$((L - 400)),$((T - 330)),$((R - L + 480)),$((B - T + 380))" "$RUN_DIR/draw-strokes.png"
    WRITES=$(writes)
    ask "set these to Vendor review"
    wait_next '^Draw: 3 marked → focus$' 5
    check "the drawing becomes the focus" $?
    wait_next '^Offer shown: 3 changes' 15
    check "draw + chat: three ghosts" $? "$(grep -E '^(Draw|Talk|Offer shown|Carry)' "$LOG" | tail -3)"
    grep '^Offer change: ' "$LOG" | tail -3 | grep -E '"row":"P-1(08|09|10)"' | grep -c '"column":"Queue","value":"Vendor review"' | grep -q 3
    check "the ghosts are P-108 to P-110's Queue" $? "$(grep '^Offer change: ' "$LOG" | tail -3 | paste -sd ';' -)"
    table_shot draw-ghosts
    mark
    press esc
    wait_next '^Dismissed$' 10
    nap 0.5
    empty 9 && empty 10 && empty 11 && [ "$(writes)" = "$WRITES" ]
    check "read back: Esc wrote nothing" $? "$(queue 9); $(queue 10); $(queue 11)"
else
    menu_open
    NAMES=$(system_events "get name of every menu item of menu 1 of $(menu_path)")
    press esc
    nap 0.3
    ! echo "$NAMES" | grep -q 'Draw mode'
    check "draw mode is hidden from the menu by default" $? "$NAMES"
    ! grep -q '^Island: compact · Carry · drawing$' "$LOG"
    check "the island never shows Carry · drawing" $?
fi

# (e) listening by speech, unclear and Esc write nothing
select_range D10:D11
printf '%s' "set these to Purchasing" > "$SPEECH"
mark
"$E2E_INPUT" hold ropt 1.6 &
HOLDER=$!
wait_next '^Island: listening$' 3
island_shot listening
wait "$HOLDER"
wait_next '^Offer shown: 2 changes' 15
check "hold right ⌥: speech offers two changes" $? "$(grep -E '^(Heard|Talk|Offer shown|Carry)' "$LOG" | tail -3)"
mark
press esc
wait_next '^Dismissed$' 10
select_range D10:D11
ask "hmm, whatever"
wait_next '^Island: missed · not understood$' 10
check "an unclear request says I heard … but don't know what to do" $? "$(grep -E '^(Chat|Talk|Carry)' "$LOG" | tail -2)"
island_shot unclear
CHATS=$(count_of '^Chat: ')
open_chat
"$E2E_INPUT" type "set these to Purchasing"
mark
press esc
wait_next '^Island: compact' 5
nap 1
[ "$(count_of '^Chat: ')" = "$CHATS" ]
check "Esc in the chat sends nothing" $?
empty 10 && empty 11 && empty 8 && empty 9 && [ "$(writes)" = "$WRITES" ]
check "read back: unclear, Esc and dismissals wrote nothing" $? "$(queue 10); $(queue 11)"
[ "$(writes)" = 3 ]
check "only the accepted chat wrote (three cells)" $? "$(writes) writes"

menu_open && menu_click 'Quit Carry'
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
numbers_close_all

finish
