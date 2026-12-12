#!/bin/bash
set -u

usage() {
    echo 'Usage: e2e/invoice-exception.sh [tab|esc|stale] [--auto-key]'
    echo 'Runs INV-01 through its first handoff. Closes all open Numbers documents without saving.'
}

MODE=${1:-tab}
KEY_MODE=${2:-manual}
case $MODE in
    -h|--help) usage; exit 0 ;;
    tab|esc|stale) ;;
    *) usage >&2; exit 2 ;;
esac
case $KEY_MODE in
    manual|--auto-key) ;;
    *) usage >&2; exit 2 ;;
esac
[ "$#" -le 2 ] || { usage >&2; exit 2; }
[ -t 0 ] || { echo 'Run from an interactive macOS terminal: the Mail and Numbers steps need an operator.' >&2; exit 2; }

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURE=$E2E_ROOT/e2e/fixtures/invoice
BOOK='Carry Invoice Orders'
TABLE='Invoice orders'
ITEM=PO-041
DISTRACTOR=PO-042
DESTINATION='Receiving review'

book_table() { echo "tell document \"$BOOK\" to tell sheet 1 to tell table \"$TABLE\""; }
cell() { numbers "$(book_table) to get value of cell \"$1\""; }
row() { numbers "$(book_table) to get value of every cell of range \"$1\""; }
select_cell() { numbers "$(book_table) to set selection range to range \"$1\"" > /dev/null; }

stage_numbers() {
    numbers_close_all || return 1
    cp "$FIXTURE/$BOOK.csv" "$RUN_DIR/" || return 1
    open -b "$NUMBERS_ID" "$RUN_DIR/$BOOK.csv" || return 1
    local start
    start=$(now)
    until numbers "exists document \"$BOOK\"" | grep -qx true; do
        over "$start" 30 && return 1
        nap 0.3
    done
    numbers "tell document \"$BOOK\" to set name of table 1 of sheet 1 to \"$TABLE\"" > /dev/null \
        && [ "$(cell A4)" = "$ITEM" ] && [ "$(cell A5)" = "$DISTRACTOR" ] \
        && select_cell A1
}

open_intake() {
    osascript -e 'on run {dir}' -e 'tell application "Finder"' \
        -e 'open (POSIX file dir as alias)' -e 'activate' \
        -e 'set current view of front window to list view' \
        -e 'end tell' -e 'end run' "$CARRY_FILE_ROOT/Intake" > /dev/null
}

select_invoice_file() {
    osascript -e 'on run {dir, itemName}' -e 'tell application "Finder"' \
        -e 'activate' -e 'select file itemName of folder (POSIX file dir as alias)' \
        -e 'end tell' -e 'end run' "$CARRY_FILE_ROOT/Intake" "$1.txt" > /dev/null
}

intake_untouched() {
    cmp -s "$CARRY_FILE_ROOT/Intake/$ITEM.txt" "$RUN_DIR/original.txt" \
        && [ ! -e "$CARRY_FILE_ROOT/$DESTINATION/$ITEM.txt" ]
}

same_distractor() {
    [ "$(row A5:E5)" = "$DISTRACTOR_BEFORE" ] \
        && cmp -s "$CARRY_FILE_ROOT/Intake/$DISTRACTOR.txt" "$RUN_DIR/distractor.txt" \
        && [ ! -e "$CARRY_FILE_ROOT/$DESTINATION/$DISTRACTOR.txt" ]
}

handoff_scope() {
    grep -F 'Offer change: ' "$LOG" | grep -F '"row":"PO-041"' | grep -Fq '"column":"Review","value":"Receiving review"' \
        && grep -F 'Offer change: ' "$LOG" | grep -Fq '"name":"PO-041.txt","from":"Intake","to":"Receiving review"'
}

E2E_FAILURE_SHOT=0
e2e_start "INV-01-$MODE"
export CARRY_FILE_ROOT=$RUN_DIR/desk
mkdir -p "$CARRY_FILE_ROOT/Intake" "$CARRY_FILE_ROOT/$DESTINATION" "$RUN_DIR/mail" || die 'could not create fixture folders'
cp "$FIXTURE/"*.eml "$RUN_DIR/mail/" || die 'could not stage Mail fixtures'
printf 'Fictional invoice %s.\n' "$ITEM" > "$RUN_DIR/original.txt"
printf 'Fictional invoice %s.\n' "$DISTRACTOR" > "$RUN_DIR/distractor.txt"
cp "$RUN_DIR/original.txt" "$CARRY_FILE_ROOT/Intake/$ITEM.txt" || die 'could not stage invoice file'
cp "$RUN_DIR/distractor.txt" "$CARRY_FILE_ROOT/Intake/$DISTRACTOR.txt" || die 'could not stage distractor file'

stage_numbers
check 'staged Numbers workbook with both orders' $? || finish
DISTRACTOR_BEFORE=$(row A5:E5) || die 'could not read distractor row'
app_start --shell --live "$FIXTURE/live.json"
wait_for '^Status: watching$' 20
check 'Carry started watching' $? || finish
open -R "$RUN_DIR/mail/invoice.eml" && open -b com.apple.mail "$RUN_DIR/mail/invoice.eml"
check 'opened the local invoice in Mail' $? || finish

printf '\n%s\n' \
    '1. In Mail, copy PO-041. In Numbers, paste into Find, locate PO-041 and close Find.' \
    '2. In the Finder mail folder, open receipt.eml in Mail. Copy 8 and paste it into C4 in Numbers.' \
    '3. Open distractor.eml in Mail and copy PO-042; do not write to its row.' \
    '4. Return to Numbers, verify PO-041, type Yes into D4 (Receipt checked), and commit the cell.' \
    '5. Return to this terminal and press Return. The script will select the invoice file, then return to Numbers.'
PREFIX_START=$(now)
read -r -t 240 _
check 'operator completed the Mail and Numbers prefix within 240 s' $? || finish
info 'operator prefix (including terminal confirmation)' "$(since "$PREFIX_START") s"
[ "$(cell C4)" = 8 ] && [ "$(cell D4)" = Yes ] && [ "$(cell E4)" = 'missing value' ] && same_distractor && intake_untouched
check 'operator values committed on PO-041 only; review and filing still untouched' $? || finish
! grep -q '^Offer shown' "$LOG" && app_running
check 'Carry stayed quiet during the operator prefix' $? || finish

case $MODE in
    stale) printf '\nThe harness will change Received to 9 and press Tab. Keep Numbers in front.\n' ;;
    *) if [ "$KEY_MODE" = manual ]; then
        printf '\nWhen the offer appears, keep Numbers in front. The terminal will tell you when to press %s.\n' "$MODE"
    fi ;;
esac
open_intake && select_invoice_file "$DISTRACTOR"
check 'staged Finder with the other invoice selected first' $? || finish
nap 0.6
numbers 'activate' > /dev/null && select_cell A1 && select_cell A4
check 'selected PO-041 by its order cell' $? || finish
nap 0.6
select_invoice_file "$ITEM"
check 'selected the matching invoice file in Finder' $? || finish
wait_for '^Trigger: numbers-to-finder$' 10 && wait_for '^Progress: Offer waits for Numbers$' 10 \
    && [ "$(frontmost_bundle)" = com.apple.finder ] && ! grep -q '^Offer shown' "$LOG"
check 'matching handoff prepared without an offer in Finder' $? || finish
RETURN_START=$(now)
numbers 'activate' > /dev/null && wait_for '^Offer shown: 2 changes$' 15
check 'Carry offered two changes on return to Numbers' $? || finish
info 'Numbers activation to offer' "$(since "$RETURN_START") s"
handoff_scope && [ "$(cell E4)" = 'missing value' ] && intake_untouched && same_distractor
check 'offer targets only PO-041 and has not applied anything' $? || finish

case $MODE in
    tab) OUTCOME='^Both changes verified$' ;;
    esc) OUTCOME='^Dismissed$' ;;
    stale) OUTCOME='^Something changed\. Nothing was done\.$' ;;
esac
RECEIVED=8
if [ "$MODE" = stale ]; then
    RECEIVED=9
    numbers "$(book_table) to set value of cell \"C4\" to $RECEIVED" > /dev/null && [ "$(cell C4)" = "$RECEIVED" ]
    check 'receipt quantity changed after the offer' $? || finish
fi
KEY_START=$(now)
if [ "$MODE" = stale ]; then
    press tab
elif [ "$KEY_MODE" = --auto-key ]; then
    press "$MODE"
else
    printf 'Press %s now in Numbers; do not switch apps.\n' "$MODE"
fi
wait_for "$OUTCOME" 20
check "Carry reported the expected $MODE outcome" $? || finish

if [ "$MODE" = tab ]; then
    [ "$(cell E4)" = "$DESTINATION" ] \
        && [ ! -e "$CARRY_FILE_ROOT/Intake/$ITEM.txt" ] \
        && cmp -s "$CARRY_FILE_ROOT/$DESTINATION/$ITEM.txt" "$RUN_DIR/original.txt"
else
    [ "$(cell E4)" = 'missing value' ] && intake_untouched
fi
check "independent Numbers and Finder readback matches $MODE" $? || finish
[ "$(cell C4)" = "$RECEIVED" ] && [ "$(cell D4)" = Yes ] && same_distractor
check 'operator input and the other order are untouched by Carry' $? || finish
if [ "$MODE" = stale ] || [ "$KEY_MODE" = --auto-key ]; then
    info 'scripted key to independent readback' "$(since "$KEY_START") s"
fi
wait_for '^Back to watching$' 20
check 'Carry settled the interaction and returned to watching' $?
[ "$(grep -c '^Offer shown' "$LOG")" = 1 ]
check 'one offer in this run' $?
finish
