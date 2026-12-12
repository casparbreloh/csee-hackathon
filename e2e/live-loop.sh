#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run) ;;
    *) echo "usage: e2e/live-loop.sh [run]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/crates/desktop/live/purchase.json
DEMO=$HOME/Documents/carry-live-loop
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

system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }
menu_path() { echo "menu bar item 1 of menu bar 1 of (first process whose unix id is $APP_PID)"; }
item_state() { system_events "get description of $(menu_path)"; }
menu_names() { system_events "get name of every menu item of menu 1 of $(menu_path)"; }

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

select_row() {
    numbers 'activate' > /dev/null
    nap 0.8
    numbers "$(table) to set selection range to range \"A$1\"" > /dev/null
    nap 0.6
}

select_file() {
    osascript -e 'on run {dir, name}' -e 'tell application "Finder"' -e 'activate' \
        -e 'select file name of folder (POSIX file dir as alias)' -e 'end tell' -e 'end run' \
        "$DEMO/$INTAKE" "$1" > /dev/null 2>&1
    nap 0.6
}

in_intake() { [ -f "$DEMO/$INTAKE/$1" ]; }

quiet_for() {
    local triggers=$1 offers=$2 seconds=$3
    nap "$seconds"
    [ "$(count_of '^Trigger: ')" = "$triggers" ] && [ "$(count_of '^Offer shown')" = "$offers" ]
}

command -v jq > /dev/null || { echo "Install jq to check the Carry recording." >&2; exit 2; }
e2e_start "live-loop-$MODE"
numbers_close_all
osascript -e "tell application \"Finder\" to close (every Finder window whose name contains \"Carry Observation\")" > /dev/null 2>&1
rm -rf "$DEMO"
mkdir -p "$DEMO/$INTAKE" "$DEMO/Vendor review" "$DEMO/Purchasing"
for id in P-104 P-105 P-106; do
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
CSV
open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" = 1 ] && break; nap 1; done
numbers "tell front document to set name of table 1 of active sheet to \"$TABLE\"" > /dev/null
numbers "$(table) to set selection range to range \"A1\"" > /dev/null
[ "$(numbers "$(table) to get value of cell \"A5\"")" = P-104 ] && [ "$(queue 5)" = "missing value" ]
check "Numbers shows the fictional requests" $? "$(numbers 'get name of front window')" || finish
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
numbers_window

export CARRY_FILE_ROOT=$DEMO
export CARRY_TRACE_RECORDING=$RUN_DIR/carry.ndjson
export CARRY_REPLAY_INPUTS=$RUN_DIR/inputs.ndjson

BIN_SHA=$(shasum -a 256 < "$E2E_BIN") || die "could not hash Carry binary"
CONFIG_REFS=$(jq -er '.profiles, (.workflows[] | .workflow, .routine)' "$CONFIG") || die "could not read live config"
CONFIG_FILES=$(
    cd "$(dirname "$CONFIG")" || exit 1
    while IFS= read -r path; do
        jq -nc --arg path "$path" --slurpfile config "$path" '{path: $path, contents: $config[0]}' || exit 1
    done <<< "$CONFIG_REFS"
) || die "could not snapshot live configuration"
printf '%s\n' "$CONFIG_FILES" | jq -s \
    --arg revision "$(git -C "$E2E_ROOT" rev-parse HEAD)" \
    --arg binary_sha256 "${BIN_SHA%% *}" --slurpfile config "$CONFIG" \
    '{checkout_revision: $revision, binary_sha256: $binary_sha256, live_config: $config[0], config_files: .}' \
    > "$RUN_DIR/run.json" || die "could not write run metadata"
app_start --shell --live "$CONFIG"
wait_for '^Status item at ' 15
read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
[ -n "${ITEM_H:-}" ] && [ "$ITEM_H" -gt 0 ]
check "status item in the menu bar" $? "$(grep -m1 '^Status item at ' "$LOG")" || finish
wait_for '^Status: watching' 10
[ "$(count_of '^Watching workflow ')" = 2 ] && [ "$(item_state)" = "Carry: watching" ]
check "live shell watches both workflows" $? "$(grep '^Watching workflow' "$LOG" | paste -sd ';' -)" || finish
nap 2

select_file P-106.txt
select_row 5
quiet_for 0 0 5
check "prefix stays quiet: P-106 file then P-104 row" $? "$(grep -E '^(Trigger|Offer|Progress)' "$LOG" | tail -2)"

select_file P-104.txt
wait_count '^Trigger: numbers-to-finder$' 1 10
check "Numbers → Finder triggers in Finder" $? "$(grep -E '^(Trigger|Progress)' "$LOG" | tail -2)" || finish
wait_count '^Progress: Offer waits for Numbers$' 1 5
nap 2
[ "$(count_of '^Offer shown')" = 0 ] && [ "$(frontmost_bundle)" = com.apple.finder ]
check "no offer while Finder is in front" $? "$(grep '^Progress' "$LOG" | tail -1)"
START=$(now)
numbers 'activate' > /dev/null
wait_count '^Offer shown: 2 changes' 1 15
check "offer appears when Numbers is in front again" $? "$(grep -E '^(Offer|Carry|Error)' "$LOG" | tail -2)" || finish
info "return → offer" "$(since "$START") s"
grep '^Offer change: ' "$LOG" | grep '"row":"P-104"' | grep -q '"column":"Queue","value":"Vendor review"' \
    && grep '^Offer change: ' "$LOG" | grep -q '"name":"P-104.txt","from":"Carry Observation Intake","to":"Vendor review"'
check "offer sets P-104's queue and moves its file" $? "$(grep '^Offer change: ' "$LOG" | paste -sd ';' -)"
nap 1
shot cross-app-offer
[ "$(queue 5)" = "missing value" ] && in_intake P-104.txt
check "the offer changes nothing by itself" $?
press tab
wait_count '^Both changes verified$' 1 20
check "Tab: both changes verified" $? "$(grep -E '^(Numbers|Finder|Both|Something|Couldn)' "$LOG" | tail -3)"
nap 0.1
shot cross-app-receipt
[ "$(queue 5)" = "Vendor review" ] && [ -f "$DEMO/Vendor review/P-104.txt" ] && ! in_intake P-104.txt
check "read back: P-104 queued and filed in Vendor review" $? "$(queue 5); $(ls "$DEMO/Vendor review" | paste -sd, -)"
wait_count '^Back to watching$' 1 10
nap 3
[ "$(count_of '^Offer shown')" = 1 ]
check "the same item is not offered again" $?

select_file P-105.txt
select_row 6
wait_count '^Trigger: finder-to-numbers$' 1 10
check "Finder → Numbers triggers in Numbers" $? "$(grep -E '^Trigger' "$LOG" | tail -2)" || finish
wait_count '^Offer shown: 1 changes' 1 15
check "offer appears without a click on the target" $? "$(grep -E '^(Offer|Carry)' "$LOG" | tail -1)" || finish
grep '^Offer change: ' "$LOG" | grep '"row":"P-105"' | grep -q '"column":"Queue","value":"Purchasing"'
check "offer sets P-105's queue to Purchasing" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
nap 1
shot finder-numbers-offer
press esc
wait_count '^Dismissed$' 1 10
check "Esc dismissed the offer" $?
nap 0.5
[ "$(queue 6)" = "missing value" ] && in_intake P-105.txt && [ "$(queue 5)" = "Vendor review" ]
check "read back: Esc wrote nothing" $? "$(queue 6)"

menu_open && menu_click 'Carry active'
wait_count '^Status: paused$' 1 5
[ "$(item_state)" = "Carry: paused" ]
check "Carry active off pauses" $? "$(item_state)" || finish
TRIGGERS=$(count_of '^Trigger: ')
OFFERS=$(count_of '^Offer shown')
select_file P-106.txt
select_row 7
quiet_for "$TRIGGERS" "$OFFERS" 6
check "paused: no trigger and no offer" $? "$(grep -E '^(Trigger|Offer)' "$LOG" | tail -1)"
[ "$(queue 7)" = "missing value" ]
check "paused: nothing written" $?

menu_open && menu_click 'Carry active'
wait_count '^Status: watching$' 2 5
check "Carry active on resumes" $? "$(grep "^Status" "$LOG" | tail -1)"
nap 2
select_file P-105.txt
select_file P-106.txt
select_row 1
select_row 7
wait_count '^Trigger: finder-to-numbers$' 2 10
check "after Resume the workflow triggers again" $? "$(grep -E '^Trigger' "$LOG" | tail -1)"
wait_count '^Offer shown' $((OFFERS + 1)) 15
check "after Resume the offer appears again" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
nap 1
press esc
wait_count '^Dismissed$' 2 10
nap 0.5
[ "$(queue 7)" = "missing value" ] && in_intake P-106.txt
check "read back: P-106 unchanged after Esc" $? "$(queue 7)"
[ "$(count_of '^Numbers: ')" = 1 ] && [ "$(count_of '^Finder: ')" = 1 ]
check "only the accepted offer wrote" $?

menu_open && menu_click 'Quit Carry'
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
jq -es '
    [.[] | select(.record == "event") | .event] as $events |
    ($events | map(select(.fact.kind == "presentation" and .fact.action == "tab"))) as $tabs |
    ($events | map(select(.fact.kind == "presentation" and .fact.action == "esc"))) as $esc |
    ($tabs[0].attempt_id) as $accepted |
    ($events | map(select(.attempt_id == $accepted))) as $attempt |
    (.[0].record == "header") and
    (.[-1].record == "complete" and .[-1].last_sequence == $events[-1].sequence) and
    ($events | all(.fact.kind != "gap")) and
    ($tabs | length == 1) and ($esc | length == 2) and
    ($attempt[0].fact.kind == "matched" and $attempt[0].fact.workflow == "numbers-to-finder") and
    ($attempt | any(.fact.kind == "presentation" and .fact.action == "shown" and .sequence < $tabs[0].sequence)) and
    ($attempt | map(select(.fact.kind == "effect" and .fact.stage == "read_back")) |
        group_by(.fact.index) | map(last | [.fact.index, .fact.result]) == [[0, "passed"], [1, "passed"]]) and
    ($events | all(.fact.kind != "effect" or .attempt_id == $accepted))
' "$CARRY_TRACE_RECORDING" > /dev/null
check "recording joins match, shown, Tab and read-backs; Esc has no effects; Quit completes" $?
jq -es --slurpfile trace "$CARRY_TRACE_RECORDING" '
    (map(select(.record == "input") | .input)) as $inputs |
    ($inputs | map(select(.kind == "decision") | .checkpoint)) as $decisions |
    (.[0].record == "header" and .[0].run_id == $trace[0].run_id) and
    (.[-1].record == "complete" and .[-1].missed == 0) and
    ($inputs | any(.kind == "observation")) and
    ($inputs | any(.kind == "desk")) and
    ([$trace[] | select(.event.fact.kind == "prepared") | .event] |
        length > 0 and all(. as $event | $decisions | any(
            .attempt_id == $event.attempt_id and .agent_trace_id == $event.agent_trace_id and
            (.context | type) == "object" and .outcome.kind == "offer"
        )))
' "$RUN_DIR/inputs.ndjson" > /dev/null
check "input recording joins observations, Desk reads and decisions to the same run" $?
numbers_close_all

finish
