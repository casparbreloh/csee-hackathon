#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) export CARRY_TALK_MODEL=0 ;;
    *) echo "usage: e2e/chat.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/crates/desktop/live/purchase.json
DEMO=$HOME/Documents/carry-chat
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
    screencapture -x -R "$((x - 40)),$((y > 8 ? y - 8 : 0)),$((w + 80)),$((h + 40))" "$RUN_DIR/island-$1.png"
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

e2e_start "chat-$MODE"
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
app_start --shell --live "$CONFIG"
wait_for '^Status item at ' 15
read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
[ -n "${ITEM_H:-}" ] && [ "$ITEM_H" -gt 0 ]
check "status item in the menu bar" $? || finish
wait_for '^Island: watching$' 10
check "the idle notch shows only the watching dot" $? "$(grep -m1 '^Island frame' "$LOG")"
read -r IX IY IW IH <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
SCREEN_W=$(osascript -e 'tell application "Finder" to get item 3 of (get bounds of window of desktop)')
[ $((IX + IW / 2)) -ge $((SCREEN_W / 2 - 1)) ] && [ $((IX + IW / 2)) -le $((SCREEN_W / 2 + 1)) ] && [ "$IY" = 0 ] && [ "$IH" -ge 20 ] && [ "$IH" -le 40 ]
check "no notch: the shape hangs from the top centre at menu-bar height" $? "x $IX y $IY w $IW h $IH · screen $SCREEN_W"
island_shot compact

button() { grep -E "^Island button: $1 " "$LOG" | tail -1 | sed -E "s/^Island button: $1 //"; }

press_button() {
    local x y w h
    read -r x y w h <<< "$(button "$1")"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
}

click_island() {
    local x y w h
    read -r x y w h <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
    click $((x + w / 2)) $((y + h / 2))
}

click_notch() {
    local x y w h
    read -r x y w h <<< "$(grep '^Island frame: ' "$LOG" | tail -1 | sed 's/^Island frame: //')"
    click $((x + w / 2)) $((y + 10))
}

last_state() { tail -n +$((MARK + 1)) "$LOG" | grep -E '^Island: ' | tail -1; }
stays_open() { ! tail -n +$((MARK + 1)) "$LOG" | grep -q -E '^Island: (watching|paused|hover|collapsed)$'; }

say_in_chat() {
    nap 0.3
    "$E2E_INPUT" type "$1"
    nap 0.3
    press return
}

turns() { grep '^Chat turns: ' "$LOG" | tail -1 | sed 's/^Chat turns: //'; }

# (a) the menu item opens the chat; a greeting gets a reply as a chat turn and writes nothing
WRITES=$(writes)
select_range A1
mark
menu_open && menu_click 'Chat with Carry'
wait_next '^Island: chat$' 5
check "menu: Chat with Carry… opens the chat" $? "$(grep -E '^(Chat|Island:)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
island_shot chat-empty
mark
say_in_chat "can you hear me"
wait_next '^Chat turns: you$' 5
check "chat: Enter adds the You turn at once" $? "$(turns)"
wait_next '^Chat turns: you · reply$' 10
check "chat: can you hear me gets a reply as a chat turn" $? "$(grep -E '^(Chat|Talk|Island:)' "$LOG" | tail -3 | paste -sd ';' -)"
stays_open
check "chat: the chat stays open after send" $? "$(last_state)"
island_shot reply
[ "$(frontmost_bundle)" = "$NUMBERS_ID" ]
check "chat: Numbers stays the front app while the chat has focus" $? "$(frontmost_bundle)"

# (b) a click on the notch row toggles the chat; help gets a usage reply that does not collapse
mark
click_notch
wait_next '^Island: (watching|paused|hover)$' 5
check "click: a click on the open notch closes the chat" $? "$(last_state)"
mark
click_island
wait_next '^Island: chat$' 5
check "click: a click on the island opens the chat" $?
mark
say_in_chat "help"
wait_next '^Chat turns: you · reply · you · reply$' 10
check "chat: help adds a second reply" $? "$(turns)"
nap 5
stays_open
check "an open chat does not auto-collapse after a reply" $? "$(last_state)"
mark
press esc
wait_next '^Island: (watching|paused|hover)$' 5
check "Esc closes the chat" $?

# (c) a request in the chat: answer, Tab, done, all as chat turns
select_range D5:D7
mark
tap
wait_next '^Island: chat$' 5
say_in_chat "set these to Vendor review"
wait_next '^Offer shown: 3 changes' 15
check "chat: the request offers three changes" $? "$(grep -E '^(Chat|Talk|Offer shown|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
wait_next '^Chat turns: .*answer$' 5
check "chat: the answer is a Carry turn" $? "$(turns)"
island_shot answer
mark
press tab
wait_next '^All 3 changes verified$' 20
check "Tab applies all three" $? "$(grep -E 'verified|Something|Couldn' "$LOG" | tail -1)"
wait_next '^Chat turns: reply · you · reply · you · answer · done$' 5
check "done is a Carry turn and the history keeps the last six" $? "$(turns)"
stays_open
check "the chat stays open after Tab" $? "$(last_state)"
[ "$(queue 5)" = "Vendor review" ] && [ "$(queue 6)" = "Vendor review" ] && [ "$(queue 7)" = "Vendor review" ]
check "read back: P-104 to P-106 are in Vendor review" $? "$(queue 5); $(queue 6); $(queue 7)"
wait_count '^Back to watching$' 1 10
island_shot history
mark
press esc
wait_next '^Island: (watching|paused|hover)$' 5
check "Esc closes the chat after done" $?

# (d) an inline question: a typed number continues the request
select_range B8:D9
mark
tap
wait_next '^Island: chat$' 5
say_in_chat "set these to Hold"
wait_next '^Chat turns: .*question$' 10
check "question: Which column gets Hold? sits in the chat" $? "$(turns)"
nap 0.3
island_shot question
mark
say_in_chat "3"
wait_next '^Chose: Queue$' 5
check "question: typing 3 chooses Queue" $? "$(grep -E '^(Chose|Question)' "$LOG" | tail -1)"
wait_next '^Offer shown: 2 changes' 15
wait_next '^Chat turns: .*answer$' 5
check "the choice continues: Set 2 rows to Hold" $? "$(turns)"
mark
press esc
wait_next '^Dismissed$' 10
nap 0.5
empty 8 && empty 9
check "read back: Esc after the answer wrote nothing" $? "$(queue 8); $(queue 9)"
if stays_open; then
    mark
    press esc
    wait_next '^Island: (watching|paused|hover)$' 5
fi

# (e) misses say what went wrong
select_range D10:D11
mark
tap
wait_next '^Island: chat$' 5
say_in_chat "paint it blue"
wait_next '^Chat turns: .*miss$' 10
check "miss: paint it blue is a miss turn in the chat" $? "$(grep -E '^(Talk|Carry)' "$LOG" | tail -2 | paste -sd ';' -)"
island_shot missed-unknown
: > "$SPEECH"
mark
"$E2E_INPUT" hold ropt 1.2
wait_next '^Island: missed · silence$' 10
check "miss: silence says nothing was heard" $? "$(grep -E '^(Talk|Carry)' "$LOG" | tail -2 | paste -sd ';' -)"
wait_next '^Island button: settings · Microphone ' 2
check "miss: silence offers Microphone settings" $? "$(button 'settings · Microphone')"
island_shot missed-silence
wait_next '^Island: collapsed$' 6
check "a spoken miss with the chat closed collapses after a few seconds" $?

# (f) Clear empties the history
mark
tap
wait_next '^Island: chat$' 5
nap 0.3
mark
press_button clear
wait_next '^Chat cleared$' 5 && wait_next '^Chat turns: $' 5
check "Clear empties the history" $? "$(turns)"
island_shot cleared
mark
press esc
wait_next '^Island: (watching|paused|hover)$' 5
nap 1
empty 8 && empty 9 && empty 10 && empty 11 && [ "$(writes)" = $((WRITES + 3)) ]
check "read back: only the accepted request wrote (three cells)" $? "$(writes) writes"

menu_open && menu_click 'Quit Carry'
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
numbers_close_all

finish
