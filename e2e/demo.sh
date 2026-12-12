#!/bin/bash
set -u
export LC_ALL=en_US.UTF-8

MODE=${1:-run}
case $MODE in
    run | record) ;;
    *) echo "usage: e2e/demo.sh [run|record]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/e2e/demo/live/demo.json
DEMO=${DEMO_ROOT:-$HOME/Documents/carry-demo}
BOOK="Purchase requests"
TABLE="Purchase requests"
INTAKE=Intake
FOLDERS=("Vendor review" Purchasing "IT review" Approval Archive)
NUMBERS_BOUNDS=(420 60 780 800)
FINDER_BOUNDS=(1220 60 880 480)
STAGE=(400 28 1720 852)
PACE=${DEMO_PACE:-0}
RECORD_SECONDS=${DEMO_RECORD_SECONDS:-100}

source_dir() {
    local candidate
    for candidate in "${DEMO_SOURCE:-}" "/Volumes/My Shared Files/carry/demo" "$HOME/CarryWork/demo"; do
        [ -n "$candidate" ] && [ -f "$candidate/open.tsv" ] && { echo "$candidate"; return 0; }
    done
    return 1
}

count_of() { grep -a -c -E "$1" "$LOG" 2>/dev/null; }

wait_count() {
    local pattern=$1 want=$2 limit=$3 start
    start=$(now)
    until [ "$(count_of "$pattern")" -ge "$want" ]; do
        app_running || return 1
        over "$start" "$limit" && return 1
        nap 0.1
    done
}

beat() { [ "$PACE" = 0 ] || nap "$PACE"; }

system_events() { osascript -e "tell application \"System Events\" to $1" 2>&1; }
table() { echo "tell front document to tell active sheet to tell table \"$TABLE\""; }
cell() { numbers "$(table) to get value of cell \"$1$2\""; }
blank() { [ "$(cell "$1" "$2")" = "missing value" ]; }

select_range() {
    numbers 'activate' > /dev/null
    nap 0.6
    local picked
    for _ in 1 2 3; do
        numbers "$(table) to set selection range to range \"$1\"" > /dev/null
        nap 0.6
        picked=$(numbers "$(table) to get name of selection range")
        [ "$picked" = "$1:$1" ] && return 0
    done
    return 1
}

show_intake() {
    osascript -e 'tell application "Finder"' -e 'activate' -e 'set selection to {}' -e 'end tell' > /dev/null 2>&1
    nap 0.8
}

finder_selection() {
    osascript -e 'tell application "Finder"' -e 'set picked to selection as list' \
        -e 'if (count of picked) is 1 then return name of item 1 of picked' -e 'return count of picked' -e 'end tell' 2>&1
}

type_select() {
    osascript -e 'tell application "Finder" to activate' > /dev/null 2>&1
    nap 0.8
    "$E2E_INPUT" type "$1"
    nap 1
    [ "$(finder_selection)" = "$1.txt" ]
    check "$1 handoff: file selected in Intake by typing its name" $? "$(finder_selection)"
}

in_intake() { [ -f "$DEMO/$INTAKE/$1.txt" ]; }
filed_in() { [ -f "$DEMO/$2/$1.txt" ] && ! in_intake "$1"; }

place() {
    local process=$1 x=$2 y=$3 w=$4 h=$5
    system_events "tell (first process whose name is \"$process\") to set position of front window to {$x, $y}" > /dev/null
    system_events "tell (first process whose name is \"$process\") to set size of front window to {$w, $h}" > /dev/null
}

stage_shot() {
    screencapture -x -R"${STAGE[0]},${STAGE[1]},${STAGE[2]},${STAGE[3]}" "$RUN_DIR/$1.png"
}

stage_record() {
    [ "$MODE" = record ] || return 0
    screencapture -x -v -V "$RECORD_SECONDS" \
        -R"${STAGE[0]},${STAGE[1]},${STAGE[2]},${STAGE[3]}" "$RUN_DIR/demo.mov" > /dev/null 2>&1 &
    REC_PID=$!
    RECORD_START=$(now)
    nap 1.5
}

stage_saved() {
    [ -n "$REC_PID" ] || return 0
    while kill -0 "$REC_PID" 2>/dev/null && ! over "$RECORD_START" $((RECORD_SECONDS + 20)); do nap 0.5; done
    wait "$REC_PID" 2>/dev/null
    REC_PID=
    [ -s "$RUN_DIR/demo.mov" ]
    check "recording saved" $? "$(ls -l "$RUN_DIR/demo.mov" 2>&1)"
}

no_writes_since() {
    [ "$(count_of '^Numbers: ')" = "$1" ] && [ "$(count_of '^Finder: ')" = "$2" ]
}

prefix() {
    local id=$1 row=$2 category=$3 size=$4 triggers offers typed
    triggers=$(count_of '^Trigger: ')
    offers=$(count_of '^Offer shown')
    show_intake
    beat
    select_range "A$row" || return 1
    beat
    select_range "D$row" || return 1
    "$E2E_INPUT" type "$category"
    nap 0.3
    beat
    press tab
    nap 0.4
    "$E2E_INPUT" type "$size"
    nap 0.3
    "$E2E_INPUT" return
    nap 1
    typed="$(cell D "$row") · $(cell E "$row")"
    [ "$typed" = "$category · $size" ]
    check "$id prefix: Category and Size typed by hand" $? "$typed" || return 1
    select_range "A$row" || return 1
    nap 2
    [ "$(count_of '^Trigger: ')" = "$triggers" ] && [ "$(count_of '^Offer shown')" = "$offers" ]
    check "$id prefix: Carry stays quiet" $? "$(grep -a -E '^(Trigger|Offer)' "$LOG" | tail -1)"
    beat
}

handoff() {
    local id=$1 triggers
    triggers=$(count_of '^Trigger: demo-purchase$')
    type_select "$id"
    wait_count '^Trigger: demo-purchase$' $((triggers + 1)) 10
    check "$id handoff: Numbers → Finder triggers" $? "$(grep -a -E '^(Trigger|Progress)' "$LOG" | tail -1)" || return 1
    beat
    numbers 'activate' > /dev/null
}

offer_has() {
    local id=$1 queue=$2 owner=$3 folder=$4 lines
    lines=$(grep -a '^Offer change: ' "$LOG" | tail -2)
    grep -a -q "\"row\":\"$id\"" <<< "$lines" \
        && grep -a -q "\"column\":\"Queue\",\"value\":\"$queue\"" <<< "$lines" \
        && grep -a -q "\"column\":\"Owner\",\"value\":\"$owner\"" <<< "$lines" \
        && grep -a -q "\"column\":\"Folder\",\"value\":\"$folder\"" <<< "$lines" \
        && grep -a -q "\"name\":\"$id.txt\",\"from\":\"$INTAKE\",\"to\":\"$folder\"" <<< "$lines"
}

branch() {
    local id=$1 row=$2 name=$3 category=$4 size=$5 queue=$6 owner=$7 folder=$8 accept=$9 offers numbers finder start done
    prefix "$id" "$row" "$category" "$size" || return 1
    offers=$(count_of '^Offer shown')
    numbers=$(count_of '^Numbers: ')
    finder=$(count_of '^Finder: ')
    handoff "$id" || return 1
    start=$(now)
    wait_count '^Offer shown: 2 changes' $((offers + 1)) 15
    check "$id $name: offer appears in Numbers" $? "$(grep -a -E '^(Offer|Carry|Progress)' "$LOG" | tail -1)" || return 1
    info "$id return → offer" "$(since "$start") s"
    offer_has "$id" "$queue" "$owner" "$folder"
    check "$id $name: offer sets $queue · $owner · $folder and files to $folder/" $? "$(grep -a '^Offer change: ' "$LOG" | tail -2 | paste -sd ';' -)"
    nap 1
    stage_shot "$id-offer"
    blank F "$row" && in_intake "$id"
    check "$id $name: the offer changes nothing by itself" $?
    beat
    if [ "$accept" = tab ]; then
        done=$(count_of '^Both changes verified$')
        press tab
        wait_count '^Both changes verified$' $((done + 1)) 20
        check "$id $name: Tab verifies both changes" $? "$(grep -a -E '^(Numbers|Finder|Both|Something|Couldn)' "$LOG" | tail -3 | paste -sd ';' -)"
        nap 0.4
        stage_shot "$id-applied"
        [ "$(cell F "$row")" = "$queue" ] && [ "$(cell G "$row")" = "$owner" ] && [ "$(cell H "$row")" = "$folder" ] \
            && filed_in "$id" "$folder"
        check "$id $name: read back $queue · $owner · $folder, file in $folder/" $? \
            "$(cell F "$row") · $(cell G "$row") · $(cell H "$row") · $(ls "$DEMO/$folder" | grep -c "^$id.txt$")"
    else
        done=$(count_of '^Dismissed$')
        press esc
        wait_count '^Dismissed$' $((done + 1)) 10
        check "$id $name: Esc dismisses" $?
        nap 0.5
        blank F "$row" && blank G "$row" && blank H "$row" && in_intake "$id" && no_writes_since "$numbers" "$finder"
        check "$id $name: read back, Esc wrote nothing" $? "$(cell F "$row") · $(ls "$DEMO/$INTAKE" | grep -c "^$id.txt$")"
    fi
    beat
}

conflict() {
    local id=$1 row=$2 category=$3 size=$4 queue=$5 offers numbers finder questions
    prefix "$id" "$row" "$category" "$size" || return 1
    offers=$(count_of '^Offer shown')
    numbers=$(count_of '^Numbers: ')
    finder=$(count_of '^Finder: ')
    questions=$(count_of '^Question: ')
    handoff "$id" || return 1
    nap 6
    [ "$(count_of '^Offer shown')" = "$offers" ]
    check "$id conflict ($category + $size): no guessed offer" $? "$(grep -a -E '^(Offer|Carry|Progress)' "$LOG" | tail -1)"
    stage_shot "$id-conflict"
    blank F "$row" && blank G "$row" && blank H "$row" && in_intake "$id" && no_writes_since "$numbers" "$finder"
    check "$id conflict: read back, nothing written" $? "$(cell F "$row")"
    if [ "$(count_of '^Question: ')" -gt "$questions" ]; then
        info "$id conflict: island question" "$(grep -a '^Question: ' "$LOG" | tail -1)"
    else
        info "$id conflict: no island question" "routines can't ask yet; expected ${queue/|/ or }?"
    fi
    beat
}

SOURCE=$(source_dir) || die "no demo data: run python3 e2e/demo/generate.py first"
e2e_start "demo-$MODE"
numbers_close_all
osascript -e 'tell application "Finder" to close every Finder window' > /dev/null 2>&1
system_events 'set visible of every process whose visible is true and name is not "Finder" and name is not "Numbers" to false' > /dev/null
rm -rf "$DEMO"
ditto "$SOURCE" "$DEMO" || die "could not copy $SOURCE"
info "data" "$SOURCE → $DEMO"
open -b "$NUMBERS_ID" "$DEMO/$BOOK.csv"
for _ in $(seq 1 30); do [ "$(numbers 'count documents')" = 1 ] && break; nap 1; done
nap 1
numbers "tell front document to set name of table 1 of active sheet to \"$TABLE\"" > /dev/null
numbers 'activate' > /dev/null
nap 0.5
system_events 'tell process "Numbers" to click menu item "Hide Inspector" of menu 1 of menu item "Inspector" of menu 1 of menu bar item "View" of menu bar 1' > /dev/null
place Numbers "${NUMBERS_BOUNDS[@]}"
numbers "$(table) to set selection range to range \"A1\"" > /dev/null
[ "$(cell A 2)" = P-248 ] && [ "$(cell A 9)" = P-241 ] && blank D 9
check "Numbers shows Purchase requests with 8 open requests on top" $? "$(numbers 'get name of front window')" || finish
osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'open (POSIX file dir as alias)' \
    -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$INTAKE" > /dev/null 2>&1
nap 1
place Finder "${FINDER_BOUNDS[@]}"
[ "$(find "$DEMO/$INTAKE" -name 'P-*.txt' | wc -l | tr -d ' ')" = 8 ]
check "Intake holds the 8 open request files" $? || finish
numbers 'activate' > /dev/null
nap 0.5
numbers_window

export CARRY_FILE_ROOT=$DEMO
app_start --shell --live "$CONFIG"
wait_for '^Status: watching' 60
[ "$(count_of '^Watching workflow ')" = 1 ]
check "live shell watches the demo workflow" $? "$(grep -a '^Watching workflow' "$LOG" | paste -sd ';' -)" || finish
nap 2
stage_record
stage_shot setup

while IFS=$'\t' read -r id row kind category size queue owner folder; do
    [ "$id" = id ] && continue
    if [ "$MODE" = record ]; then
        case $id in P-241 | P-243 | P-246) ;; *) continue ;; esac
    fi
    case $kind in
        conflict) conflict "$id" "$row" "$category" "$size" "$queue" ;;
        *)
            accept=tab
            [ "$id" = P-248 ] && accept=esc
            branch "$id" "$row" "$kind" "$category" "$size" "$queue" "$owner" "$folder" "$accept"
            ;;
    esac
done < "$DEMO/open.tsv"

nap 1
stage_saved
for folder in "${FOLDERS[@]}"; do
    info "files in $folder" "$(ls "$DEMO/$folder" | grep -c '\.txt$')"
done
numbers_close_all
finish
