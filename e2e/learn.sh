#!/bin/bash
set -u

MODE=${1:-run}
case $MODE in
    run|fast) ;;
    *) echo "usage: e2e/learn.sh [run|fast]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

CONFIG=$E2E_ROOT/crates/desktop/live/learn.json
DEMO=$HOME/Documents/carry-learn
FORMS="Carry Requests"
FORM_APP=$E2E_ROOT/target/e2e/$FORMS.app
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

offers() { count_of '^Offer shown'; }

quiet_for() {
    local offers=$1 seconds=$2
    nap "$seconds"
    [ "$(offers)" = "$offers" ]
}

last_history() { grep -E '^Learn: recorded ' "$LOG" | tail -1 | sed -E 's/.* · ([0-9]+) in history$/\1/'; }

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

sheet() { echo "tell document \"$1\" to tell active sheet to tell table \"$2\""; }
cell_of() { numbers "$(sheet "$1" "$2") to get value of cell \"$3\""; }

numbers_book() {
    local book=$1 table=$2 count
    count=$(numbers 'count documents')
    open -b "$NUMBERS_ID" "$DEMO/$book.csv"
    for _ in $(seq 1 30); do [ "$(numbers 'count documents')" -gt "$count" ] && break; nap 1; done
    nap 1
    numbers "tell front document to set name of table 1 of active sheet to \"$table\"" > /dev/null
    numbers "$(sheet "$book" "$table") to set selection range to range \"A1\"" > /dev/null
}

select_cell() {
    numbers 'activate' > /dev/null
    nap 0.6
    local said picked
    for _ in 1 2 3; do
        said=$(numbers "$(sheet "$1" "$2") to set selection range to range \"$3\"")
        nap 0.8
        picked=$(numbers "$(sheet "$1" "$2") to get name of selection range")
        [ "$picked" = "$3:$3" ] && return 0
    done
    info "could not select $3" "$said; $picked; $(numbers 'get name of every document')"
    return 1
}

fill_cell() {
    "$E2E_INPUT" type "$1"
    nap 0.3
    "$E2E_INPUT" return
    nap 1
}

form_field() {
    system_events "tell process \"$FORMS\" to get value of text field $2 of window \"Request $1\""
}

click_field() {
    local x y w h
    read -r x y w h <<< "$(system_events "tell process \"$FORMS\" to get {position, size} of text field $2 of window \"Request $1\"" | tr -d ',')"
    [ -n "${h:-}" ] || return 1
    click $((x + w / 2)) $((y + h / 2))
    nap 0.8
}

fill_form() {
    click_field "$1" 1 || return 1
    "$E2E_INPUT" type "Mira Okafor"
    nap 0.3
    press tab
    nap 0.5
    "$E2E_INPUT" type "Vendor review"
    nap 0.3
}

finder_window() {
    osascript -e 'on run {dir}' -e 'tell application "Finder"' -e 'activate' -e 'open (POSIX file dir as alias)' \
        -e 'set current view of front window to list view' -e 'end tell' -e 'end run' "$DEMO/$1" > /dev/null 2>&1
    nap 1
}

select_file() {
    osascript -e 'on run {dir, name}' -e 'tell application "Finder"' -e 'activate' \
        -e 'open (POSIX file dir as alias)' -e 'select file name of folder (POSIX file dir as alias)' \
        -e 'end tell' -e 'end run' "$DEMO/Inbox" "$1" > /dev/null 2>&1
    nap 1
}

move_by_hand() {
    select_file "$1"
    "$E2E_INPUT" key 8 cmd
    nap 0.6
    finder_window Filed
    "$E2E_INPUT" key 9 cmd opt
    nap 1.5
}

in_folder() { [ -f "$DEMO/$1/$2" ]; }

tab_until() {
    local pattern=$1 want=$2 stops
    for _ in 1 2 3 4; do
        stops=$(count_of '^Marker at stop ')
        press tab
        wait_count "$pattern" "$want" 2 && return 0
        [ "$(count_of '^Marker at stop ')" -gt "$stops" ] || break
    done
    wait_count "$pattern" "$want" 20
}

e2e_start "learn-$MODE"
numbers_close_all
pkill -x "$FORMS" 2>/dev/null
osascript -e 'tell application "Finder" to close (every Finder window whose name is "Inbox" or name is "Filed")' > /dev/null 2>&1
rm -rf "$DEMO"
mkdir -p "$DEMO/Inbox" "$DEMO/Filed"
for n in 01 02 03 04 05; do
    printf 'Fictional scan %s.\n' "$n" > "$DEMO/Inbox/Scan-$n.pdf"
done
cat > "$DEMO/Workshop.csv" <<'CSV'
Ticket,Device,Bench,Status
T-201,Kettle,B2,
T-202,Toaster,B5,
T-203,Desk lamp,B7,
T-204,Radio,B2,
T-205,Fan,B3,
T-206,Clock,B5,
CSV
cat > "$DEMO/Returns.csv" <<'CSV'
Return,Item,Decision
X-11,Headphones,
X-12,Charger,
X-13,Keyboard,
X-14,Webcam,
CSV
if [ ! -x "$FORM_APP/Contents/MacOS/$FORMS" ] || [ "$E2E_ROOT/e2e/requests.swift" -nt "$FORM_APP/Contents/MacOS/$FORMS" ]; then
    mkdir -p "$FORM_APP/Contents/MacOS"
    swiftc -O -o "$FORM_APP/Contents/MacOS/$FORMS" "$E2E_ROOT/e2e/requests.swift" || die "could not compile e2e/requests.swift"
    cat > "$FORM_APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.carry-requests</string>
<key>CFBundleName</key><string>$FORMS</string>
<key>CFBundleExecutable</key><string>$FORMS</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
fi

numbers_book Workshop Repairs
[ "$(cell_of Workshop Repairs A4)" = T-203 ] && [ "$(cell_of Workshop Repairs D4)" = "missing value" ]
check "Numbers shows a new fictional table" $? "$(numbers 'get name of front window')" || finish
numbers_window
info "numbers window" "$WIN_X $WIN_Y $WIN_W $WIN_H"

export CARRY_FILE_ROOT=$DEMO
app_start --shell --live "$CONFIG"
wait_for '^Status item at ' 15
read -r ITEM_X ITEM_Y ITEM_W ITEM_H <<< "$(system_events "get {position, size} of $(menu_path)" | tr -d ',')"
wait_for '^Status: watching' 10
grep -q '^Learning from repeated edits$' "$LOG" && [ "$(count_of '^Watching workflow ')" = 2 ]
check "live shell learns next to its workflows" $? "$(grep -E '^(Learning|Watching)' "$LOG" | paste -sd ';' -)" || finish
nap 2

if [ "$MODE" = fast ]; then
    select_cell Workshop Repairs D2 || finish
    "$E2E_INPUT" type B2 && "$E2E_INPUT" return && \
        "$E2E_INPUT" type B5 && "$E2E_INPUT" return
    check "two copy examples entered without a pause between rows" $? || finish
    wait_count '^Learn: recorded cells edit in Numbers' 2 10
    check "both quick edits were captured" $? "$(grep '^Learn:' "$LOG" | tail -3)" || finish
    wait_count '^Offer shown: 1 changes' 1 10
    check "third row shows an offer" $? || finish
    grep '^Offer change: ' "$LOG" | tail -1 | grep -q '"row":"T-203".*"column":"Status","value":"B7"'
    check "copy offer takes B7 from the new row" $? || finish
    [ "$(cell_of Workshop Repairs D4)" = "missing value" ]
    check "offer has not written the value" $? || finish
    tab_until '^Numbers: ' 1
    check "Tab verifies the learned edit" $? || finish
    [ "$(cell_of Workshop Repairs D4)" = B7 ]
    check "read back: T-203 Status is B7" $?
    finish
fi

info "numbers case starts" "$(now)"
select_cell Workshop Repairs D2
fill_cell Triaged
wait_count '^Learn: recorded cells edit in Numbers' 1 10
check "Numbers: the first manual edit is recorded" $? "$(grep '^Learn' "$LOG" | tail -1)" || finish
[ "$(offers)" = 0 ]
check "one example offers nothing" $?
select_cell Workshop Repairs D3
START=$(now)
fill_cell Triaged
wait_count '^Offer shown: 1 changes' 1 15
check "Numbers: after two rows, the third row is offered" $? "$(grep -E '^(Learn|Offer|Carry)' "$LOG" | tail -3)" || finish
info "return → offer" "$(since "$START") s"
grep '^Offer change: ' "$LOG" | tail -1 | grep '"row":"T-203"' | grep -q '"column":"Status","value":"Triaged"'
check "the offer fills T-203's Status with Triaged" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
nap 1
shot numbers-offer
[ "$(cell_of Workshop Repairs D4)" = "missing value" ]
check "the offer changes nothing by itself" $?
numbers "$(sheet Workshop Repairs) to set selection range to range \"D4\"" > /dev/null
nap 0.8
tab_until '^Numbers: ' 1
check "Tab: Numbers verified" $? "$(grep -E '^(Numbers|Something|Couldn)' "$LOG" | tail -2)"
nap 0.5
shot numbers-receipt
[ "$(cell_of Workshop Repairs D4)" = Triaged ] && [ "$(cell_of Workshop Repairs D5)" = "missing value" ]
check "read back: T-203 Triaged, T-204 untouched" $? "$(cell_of Workshop Repairs D4)"
wait_count '^Back to watching$' 1 10
OFFERS=$(offers)
select_cell Workshop Repairs D2
wait_count "^Learn: Carry's own cells write in Numbers is not an example$" 1 10
check "Carry's own cell write is not an example" $? "$(grep '^Learn' "$LOG" | tail -2 | paste -sd ';' -)"
quiet_for "$OFFERS" 4 && [ "$(last_history)" = 2 ]
check "the accepted write offers nothing by itself" $? "history $(last_history)"
info "numbers case ends" "$(now)"

select_cell Workshop Repairs D6
wait_count '^Offer shown' $((OFFERS + 1)) 15
check "T-205 is offered on selection" $? "$(grep '^Offer change: ' "$LOG" | tail -1)" || finish
nap 0.5
press esc
wait_count '^Dismissed$' 1 10
check "Esc dismissed the offer" $?
nap 0.5
[ "$(cell_of Workshop Repairs D6)" = "missing value" ]
check "read back: Esc wrote nothing" $? "$(cell_of Workshop Repairs D6)"

numbers_book Returns Returns
OFFERS=$(offers)
QUIET=$(count_of '^Carry stays quiet$')
select_cell Returns Returns C2
fill_cell Refund
select_cell Returns Returns C3
fill_cell Exchange
wait_count '^Learn: recorded cells edit in Numbers' 4 10
check "disagreeing edits are recorded" $? "$(grep '^Learn' "$LOG" | tail -2 | paste -sd ';' -)"
wait_count '^Carry stays quiet$' $((QUIET + 1)) 10 && quiet_for "$OFFERS" 3
check "disagreeing examples stay quiet" $? "$(grep -E '^(Learn|Offer|Carry)' "$LOG" | tail -2 | paste -sd ';' -)"
[ "$(cell_of Returns Returns C4)" = "missing value" ]
check "read back: X-13 untouched" $?

open -n "$FORM_APP"
for _ in $(seq 1 20); do [ "$(system_events "count windows of process \"$FORMS\"")" = 3 ] && break; nap 0.5; done
[ "$(system_events "count windows of process \"$FORMS\"")" = 3 ]
check "the fictional form app shows three requests" $? || finish
fill_form R-501
fill_form R-502
wait_count '^Learn: recorded text edit in Carry Requests' 3 10
check "Form: the manual fields are recorded" $? "$(grep '^Learn' "$LOG" | tail -1)" || finish
OFFERS=$(offers)
click_field R-503 1
wait_count '^Offer shown' $((OFFERS + 1)) 15
check "Form: after two requests, the third is offered" $? "$(grep -E '^(Learn|Offer|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep '"label":"Owner","value":"Mira Okafor"' | grep -q '"label":"Queue","value":"Vendor review"'
check "the offer fills Owner and Queue" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
nap 1
shot form-offer
[ -z "$(form_field R-503 1)" ] && [ -z "$(form_field R-503 2)" ]
check "the form offer changes nothing by itself" $?
tab_until "^$FORMS: " 1
check "Tab through both fields fills the form" $? "$(grep -E "^($FORMS|Something|Couldn)" "$LOG" | tail -2)"
nap 0.5
[ "$(form_field R-503 1)" = "Mira Okafor" ] && [ "$(form_field R-503 2)" = "Vendor review" ]
check "read back: R-503 Owner and Queue" $? "$(form_field R-503 1); $(form_field R-503 2)"
wait_count '^Back to watching$' 3 10
OFFERS=$(offers)
click_field R-501 2
wait_count "^Learn: Carry's own text write in $FORMS is not an example$" 1 10
check "Carry's own field write is not an example" $? "$(grep '^Learn' "$LOG" | tail -2 | paste -sd ';' -)"
quiet_for "$OFFERS" 3
check "the accepted form offers nothing by itself" $?
pkill -x "$FORMS"

finder_window Filed
finder_window Inbox
move_by_hand Scan-01.pdf
move_by_hand Scan-02.pdf
in_folder Filed Scan-01.pdf && in_folder Filed Scan-02.pdf && ! in_folder Inbox Scan-01.pdf
check "Finder: two files moved by hand" $? "$(ls "$DEMO/Filed" | paste -sd, -)" || finish
wait_count '^Learn: recorded file edit in Finder' 2 10
check "Finder: both moves are recorded" $? "$(grep '^Learn' "$LOG" | tail -1)"
OFFERS=$(offers)
select_file Scan-03.pdf
wait_count '^Offer shown' $((OFFERS + 1)) 15
check "Finder: the selected third file is offered" $? "$(grep -E '^(Learn|Offer|Carry)' "$LOG" | tail -3 | paste -sd ';' -)" || finish
grep '^Offer change: ' "$LOG" | tail -1 | grep -q '"name":"Scan-03.pdf","from":"Inbox","to":"Filed"'
check "the offer moves Scan-03 to Filed" $? "$(grep '^Offer change: ' "$LOG" | tail -1)"
nap 1
shot finder-offer
in_folder Inbox Scan-03.pdf
check "the file offer moves nothing by itself" $?
tab_until '^Finder: ' 1
check "Tab: Finder verified" $? "$(grep -E '^(Finder|Something|Couldn)' "$LOG" | tail -2)"
nap 0.5
in_folder Filed Scan-03.pdf && ! in_folder Inbox Scan-03.pdf && in_folder Inbox Scan-04.pdf
check "read back: Scan-03 moved, Scan-04 stays" $? "$(ls "$DEMO/Inbox" | paste -sd, -)"
OFFERS=$(offers)
wait_count "^Learn: Carry's own file write in Finder is not an example$" 1 10
check "Carry's own move is not an example" $? "$(grep '^Learn' "$LOG" | tail -2 | paste -sd ';' -)"
quiet_for "$OFFERS" 4
check "the accepted move offers nothing by itself" $?
[ "$(count_of '^(Numbers|Finder|Carry Requests): ')" = 3 ]
check "only the three accepted offers wrote" $? "$(grep -E '^(Numbers|Finder|Carry Requests): ' "$LOG" | paste -sd ';' -)"

for number in 04 05; do
    name="Scan-$number.pdf"
    file="$DEMO/Inbox/$name"
    OFFERS=$(offers)
    select_file "$name"
    wait_count '^Offer shown' $((OFFERS + 1)) 15 &&
        grep '^Offer change: ' "$LOG" | tail -1 | grep -qF "\"name\":\"$name\""
    check "$name is offered before the file changes" $? || finish
    returned=$(count_of '^Back to watching$')
    blocked=$(count_of '^Finder: .*Outcome\(ContextChanged\)')
    if [ "$number" = 04 ]; then
        printf 'Edited before Tab.\n' >> "$file"
    else
        cp "$file" "$DEMO/other" && mv -f "$DEMO/other" "$file"
    fi
    check "changed $name while the offer was visible" $? || finish
    before=$(stat -f '%i %z' "$file")
    press tab
    wait_count '^Back to watching$' $((returned + 1)) 10 &&
        [ "$(count_of '^Finder: .*Outcome\(ContextChanged\)')" = "$((blocked + 1))" ] &&
        in_folder Inbox "$name" && ! in_folder Filed "$name" &&
        [ "$(stat -f '%i %z' "$file")" = "$before" ] &&
        [ "$(count_of '^Finder: .*Outcome\(Verified\)')" = 1 ]
    check "Tab leaves changed $name in Inbox without verified credit" $? "$(grep '^Finder: ' "$LOG" | tail -1)"
done

menu_open && menu_click 'Quit Carry'
wait_for '^Quit$' 5
check "Quit from the menu" $?
app_finish 10
numbers_close_all
osascript -e 'tell application "Finder" to close (every Finder window whose name is "Inbox" or name is "Filed")' > /dev/null 2>&1

finish
