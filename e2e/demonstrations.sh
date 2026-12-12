#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) ;;
    *) echo "usage: e2e/demonstrations.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

DEMO=$HOME/Documents/carry-demonstrations
BOOK="Purchase requests"
NOTE="P-103 note.txt"
SECONDS_RECORDING=${DEMO_RECORD_SECONDS:-45}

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
sheet() { echo "tell document \"$1\" to tell active sheet to tell table \"$2\""; }
cell_of() { numbers "$(sheet "$BOOK" "$BOOK") to get value of cell \"$1\""; }
textedit() { osascript -e "tell application id \"com.apple.TextEdit\" to $1" 2>&1; }

select_cell() {
    numbers 'activate' > /dev/null
    nap 0.6
    local picked
    for _ in 1 2 3; do
        numbers "$(sheet "$BOOK" "$BOOK") to set selection range to range \"$1\"" > /dev/null
        nap 0.8
        picked=$(numbers "$(sheet "$BOOK" "$BOOK") to get name of selection range")
        [ "$picked" = "$1:$1" ] && return 0
    done
    return 1
}

finder_window() {
    osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'activate' -e 'open (POSIX file dir as alias)' \
        -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$1" > /dev/null 2>&1
    nap 1
}

select_file() {
    osascript -e 'on run {dir, name}' -e 'tell application "Finder"' -e 'activate' \
        -e 'open (POSIX file dir as alias)' -e 'select file name of folder (POSIX file dir as alias)' \
        -e 'end tell' -e 'end run' "$DEMO/$1" "$2" > /dev/null 2>&1
    nap 1
}

click_text_area() {
    local x y w h
    read -r x y w h <<< "$(system_events "tell process \"TextEdit\" to get {position, size} of window \"$NOTE\"" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
    nap 0.6
}

step_line() { grep -E "^Demonstrations: .* step $1 · " "$LOG" | tail -1; }

e2e_start "demonstrations-$MODE"
numbers_close_all
textedit 'close every document saving no' > /dev/null
finder_close_matching Intake
finder_close_matching "Vendor review"
rm -rf "$DEMO"
mkdir -p "$DEMO/Intake" "$DEMO/Vendor review" "$DEMO/Drafts"
for id in P-101 P-102 P-103 P-104; do
    printf 'Purchase request %s\nSupplier: fictional\n' "$id" > "$DEMO/Intake/$id.txt"
done
: > "$DEMO/Drafts/$NOTE"
cat > "$DEMO/$BOOK.csv" <<'CSV'
ID,Supplier,Amount,Queue
P-101,Alder Labs,420,
P-102,Birch Supply,1250,
P-103,Cedar Tools,780,
P-104,Dune Paper,95,
CSV

open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" -gt 0 ] && break; nap 1; done
nap 1
numbers "tell front document to set name of table 1 of active sheet to \"$BOOK\"" > /dev/null
[ "$(cell_of A4)" = P-103 ] && [ "$(cell_of D4)" = "missing value" ]
check "Numbers shows the fictional table" $? "$(numbers 'get name of front window')" || finish

STORE=$RUN_DIR/store
export CARRY_FILE_ROOT=$DEMO CARRY_DEMONSTRATIONS_DIR=$STORE
app_start --record-demonstrations "$SECONDS_RECORDING"
wait_for '^Demonstrations: watching' 15
check "recorder starts, opt-in, into the run's store" $? "$(head -1 "$LOG")" || finish
nap 2

select_cell D4
"$E2E_INPUT" type "Vendor review"
nap 0.3
"$E2E_INPUT" return
wait_count '^Demonstrations: .* step 1 · ' 1 15
check "Numbers: the typed cell is step 1" $? "$(step_line 1)" || finish

select_file Intake P-103.txt
"$E2E_INPUT" key 8 cmd
nap 0.6
finder_window "Vendor review"
"$E2E_INPUT" key 9 cmd opt
wait_count '^Demonstrations: .* step 2 · ' 1 15
check "Finder: the move by hand is step 2" $? "$(step_line 2)" || finish

open -a TextEdit "$DEMO/Drafts/$NOTE"
for _ in $(seq 1 20); do [ "$(textedit 'count documents')" -gt 0 ] && break; nap 0.5; done
textedit 'activate' > /dev/null
nap 1
click_text_area
"$E2E_INPUT" type "Please send the W-9 form for Cedar Tools."
nap 0.5
osascript -e 'tell application "Finder" to activate' > /dev/null
wait_count '^Demonstrations: .* step 3 · ' 1 15
check "TextEdit: the note is step 3" $? "$(step_line 3)" || finish

app_finish $((SECONDS_RECORDING + 20))
"$E2E_BIN" --demonstrations > "$RUN_DIR/plan.txt" 2>&1
"$E2E_BIN" --demonstrations --log > "$RUN_DIR/events.ndjson" 2>&1
cat "$RUN_DIR/plan.txt"

grep -c '^Case ' "$RUN_DIR/plan.txt" | grep -qx 1
check "one case" $? "$(grep '^Case ' "$RUN_DIR/plan.txt")"
grep -q '^  1\. Numbers · Purchase requests · row P-103 · set Queue = "Vendor review" · ' "$RUN_DIR/plan.txt" \
    && grep -q '^  2\. Finder · move P-103.txt from Intake to Vendor review · ' "$RUN_DIR/plan.txt" \
    && grep -q '^  3\. TextEdit · P-103 note · text "Please send the W-9 …" · ' "$RUN_DIR/plan.txt"
check "plan: three steps in order, each with a keyframe" $?
mkdir -p "$RUN_DIR/keyframes"
cp "$STORE"/keyframes/*.jpg "$RUN_DIR/keyframes/" 2>/dev/null
[ "$(find "$RUN_DIR/keyframes" -name '*.jpg' | wc -l | tr -d ' ')" = 3 ]
check "three keyframes" $? "$(ls "$RUN_DIR/keyframes" | paste -sd ' ' -)"
for frame in "$RUN_DIR"/keyframes/*.jpg; do
    info "keyframe $(basename "$frame")" "$(sips -g pixelWidth -g pixelHeight "$frame" | awk '/pixel/ {print $2}' | paste -sd x -) · $(wc -c < "$frame" | tr -d ' ') bytes"
done
[ "$(wc -l < "$RUN_DIR/events.ndjson" | tr -d ' ')" = 3 ] && ! grep -q 'Cedar Tools' "$RUN_DIR/events.ndjson"
check "event log: three events, no note text" $? "$(cut -c1-160 "$RUN_DIR/events.ndjson" | head -1)"
[ -f "$DEMO/Vendor review/P-103.txt" ] && [ "$(cell_of D4)" = "Vendor review" ]
check "read back: the user's own changes are in place" $?
[ "$(stat -f %Lp "$STORE")" = 700 ] && [ "$(stat -f %Lp "$STORE/changes.ndjson")" = 600 ]
check "store is private (0700, 0600)" $?

textedit 'close every document saving no' > /dev/null
finish
