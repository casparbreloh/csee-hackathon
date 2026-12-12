#!/bin/bash
set -u

MODE=${1:-grammar}
case $MODE in
    grammar) export CARRY_TALK_MODEL=0 ;;
    model) export CARRY_TALK_MODEL=1 ;;
    *) echo "usage: e2e/talk.sh [grammar|model]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/crates/desktop/live/purchase.json
DEMO=$HOME/Documents/carry-talk
INTAKE="Carry Observation Intake"
BOOK="Carry Observation Requests"
TABLE="Purchase requests"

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

system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }
menu_path() { echo "menu bar item 1 of menu bar 1 of (first process whose unix id is $APP_PID)"; }

quit_from_menu() {
    local x y w h opened
    read -r x y w h <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    opened=$(count_of '^Menu opened$')
    click $((x + w / 2)) $((y + h / 2))
    wait_count '^Menu opened$' $((opened + 1)) 5 || return 1
    nap 0.3
    read -r x y w h <<< "$(system_events "get {position, size} of (first menu item of menu 1 of $(menu_path) whose name starts with \"Quit\")" | tr -d ',')"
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

speak() {
    if [ "${E2E_SPEECH:-audio}" = transcript ]; then
        printf '%s' "$1" > "$SPEECH"
    else
        say -o "$SPEECH" "$1"
    fi
}

hold() {
    "$E2E_INPUT" hold "$1" "$2"
}

hold_shot() {
    "$E2E_INPUT" hold "$1" "$2" &
    local holder=$!
    nap 0.9
    shot "$3"
    wait "$holder"
}

latency() {
    grep -E 'talk · release → ghost' "$LOG" | tail -1 | sed -E 's/.*· ([0-9]+) ms$/\1 ms/'
}

e2e_start "talk-$MODE"
if [ "${E2E_SPEECH:-audio}" = transcript ]; then
    SPEECH=$RUN_DIR/transcript.txt
    export CARRY_SPEECH_TRANSCRIPT=$SPEECH
else
    SPEECH=$RUN_DIR/speech.aiff
    export CARRY_SPEECH_FILE=$SPEECH
fi
info "speech" "${E2E_SPEECH:-audio}"
numbers_close_all
osascript -e "tell application \"Finder\" to close (every Finder window whose name contains \"Carry Observation\")" > /dev/null 2>&1
rm -rf "$DEMO"
mkdir -p "$DEMO/$INTAKE" "$DEMO/Vendor review" "$DEMO/Purchasing"
printf 'Fictional purchase request P-106.\n' > "$DEMO/$INTAKE/P-106.txt"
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
CSV
open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" = 1 ] && break; nap 1; done
numbers "tell front document to set name of table 1 of active sheet to \"$TABLE\"" > /dev/null
numbers "$(table) to set selection range to range \"A1\"" > /dev/null
[ "$(numbers "$(table) to get value of cell \"A8\"")" = P-107 ] && empty 8
check "Numbers shows the fictional requests" $? "$(numbers 'get name of front window')" || finish
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
numbers_window

export CARRY_FILE_ROOT=$DEMO
app_start --shell --live "$CONFIG"
wait_for '^Talk: tap ' 15
check "talk is ready" $? "$(grep -E '^Talk' "$LOG" | paste -sd ';' -)" || finish
if [ "${E2E_SPEECH:-audio}" = audio ]; then
    grep -q '^Talk: tap .* · Apple on-device · .* · file$' "$LOG"
    check "on-device recognition for the recording" $? || finish
fi
grep -q "^Talk model: $([ "$MODE" = model ] && echo "${CARRY_MODEL:-gpt}" || echo none)" "$LOG"
check "talk uses the $MODE" $? "$(grep '^Talk model' "$LOG")"
wait_for '^Status: watching' 10
nap 2

echo "== (a) Do: three rows, right ⌥"
select_range "D8:D10"
speak "Set these to vendor review."
OFFERS=$(count_of '^Offer shown: 3 changes')
hold_shot ropt 1.6 do-listening
wait_count '^Offer shown: 3 changes' $((OFFERS + 1)) 20
check "Do: three ghosts after speaking" $? "$(grep -E '^(Heard|Talk|Offer shown|Carry)' "$LOG" | tail -4 | paste -sd ';' -)" || finish
info "Do: release → ghost" "$(latency)"
info "Do: heard" "$(grep '^Heard: ' "$LOG" | tail -1)"
for row in P-107 P-108 P-109; do
    grep '^Offer change: ' "$LOG" | tail -3 | grep "\"row\":\"$row\"" | grep -q '"column":"Queue","value":"Vendor review"'
    check "Do: $row ghosts Vendor review" $?
done
shot do-ghosts
empty 8 && empty 9 && empty 10
check "Do: the ghosts change nothing by themselves" $?
press tab
wait_count '^All 3 changes verified$' 1 20
check "Do: Tab verified all three" $? "$(grep -E 'verified|Something|Couldn' "$LOG" | tail -1)"
nap 0.5
[ "$(queue 8)" = "Vendor review" ] && [ "$(queue 9)" = "Vendor review" ] && [ "$(queue 10)" = "Vendor review" ]
check "Do: read back P-107..P-109 = Vendor review" $? "$(queue 8); $(queue 9); $(queue 10)"
wait_count '^Back to watching$' 1 10

echo "== (c) Esc writes nothing"
select_range "D5:D6"
speak "Set these to purchasing."
OFFERS=$(count_of '^Offer shown: 2 changes')
hold ropt 1.4
wait_count '^Offer shown: 2 changes' $((OFFERS + 1)) 20
check "Esc: two ghosts offered" $? "$(grep -E '^(Heard|Offer shown|Carry)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
info "Esc case: release → ghost" "$(latency)"
press esc
wait_count '^Dismissed$' 1 10
check "Esc dismissed" $?
nap 0.5
empty 5 && empty 6
check "Esc: read back P-104, P-105 unchanged" $? "$(queue 5); $(queue 6)"
wait_count '^Back to watching$' 2 10

echo "== (d) unclear speech stays quiet"
select_range "D5:D6"
speak "What a lovely afternoon for a walk."
OFFERS=$(count_of '^Offer shown')
QUIET=$(count_of '^Carry stays quiet$|^Talk: nothing heard$')
hold ropt 1.8
wait_count '^Carry stays quiet$|^Talk: nothing heard$' $((QUIET + 1)) 20
check "unclear: Carry stays quiet" $? "$(grep -E '^(Heard|Talk|Carry)' "$LOG" | tail -2 | paste -sd ';' -)"
nap 2
[ "$(count_of '^Offer shown')" = "$OFFERS" ] && empty 5 && empty 6
check "unclear: no offer and nothing written" $?

echo "== (b) Correct: hold Tab on a suggestion"
osascript -e 'tell application "Finder" to activate' > /dev/null
nap 0.8
select_range "A7"
OFFERS=$(count_of '^Offer shown: 2 changes')
select_file P-106.txt
wait_count '^Trigger: numbers-to-finder$' 1 10
check "Correct: Numbers → Finder triggers for P-106" $? "$(grep -E '^(Trigger|Progress)' "$LOG" | tail -2 | paste -sd ';' -)" || finish
numbers 'activate' > /dev/null
wait_count '^Offer shown: 2 changes' $((OFFERS + 1)) 20
check "Correct: Carry suggests a queue and a file move for P-106" $? "$(grep '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -2 | grep '"row":"P-106"' | grep -q '"value":"Vendor review"' \
    && grep '^Offer change: ' "$LOG" | tail -1 | grep -q '"name":"P-106.txt","from":"Carry Observation Intake","to":"Vendor review"'
check "Correct: the suggestion is Vendor review" $? "$(grep '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)"
nap 1
shot correct-before
speak "No, purchasing."
CORRECTED=$(count_of '^Corrected$')
hold_shot tab 1.6 correct-listening
wait_count '^Corrected$' $((CORRECTED + 1)) 20
check "Correct: held Tab corrected the suggestion" $? "$(grep -E '^(Heard|Talk|Corrected|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
info "Correct: release → ghost" "$(latency)"
wait_count '^Offer change: .*"to":"Purchasing"' 1 10
grep '^Offer change: ' "$LOG" | tail -2 | grep '"row":"P-106"' | grep -q '"value":"Purchasing"' \
    && grep '^Offer change: ' "$LOG" | tail -1 | grep -q '"to":"Purchasing"'
check "Correct: the ghost and the file move now say Purchasing" $? "$(grep '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)"
nap 0.5
shot correct-after
empty 7 && [ -f "$DEMO/$INTAKE/P-106.txt" ]
check "Correct: nothing written before Tab" $?
press tab
wait_count '^Both changes verified$' 1 20
check "Correct: Tab verified both changes" $? "$(grep -E 'verified|Something|Couldn' "$LOG" | tail -1)"
nap 0.5
[ "$(queue 7)" = "Purchasing" ] && [ -f "$DEMO/Purchasing/P-106.txt" ] && [ ! -f "$DEMO/$INTAKE/P-106.txt" ]
check "Correct: read back P-106 = Purchasing, file in Purchasing" $? "$(queue 7); $(ls "$DEMO/Purchasing" | paste -sd, -)"
empty 5 && empty 6 && [ "$(queue 8)" = "Vendor review" ]
check "only accepted offers wrote" $?

echo "== quit"
quit_from_menu
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
numbers_close_all
finish
