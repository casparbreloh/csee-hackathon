#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | esc) ;;
    *) echo "usage: e2e/form.sh tab|esc" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURE=$E2E_ROOT/crates/agent/tests/fixtures/textedit-find-replace.json
DOCUMENT="Reminder for invoice INV-2041"

textedit() { osascript -e "tell application \"TextEdit\" to $1" 2>&1; }
document_text() { textedit 'get text of front document' | tr -d '\r'; }
fields() {
    osascript -e 'tell application "System Events" to tell process "TextEdit" to get value of text fields of scroll area 1 of window 1' 2>&1
}

e2e_start "form-$MODE"
textedit 'close every document saving no' > /dev/null
textedit "make new document with properties {text:\"$DOCUMENT\"}" > /dev/null
textedit 'activate' > /dev/null
nap 1
osascript -e 'tell application "System Events" to keystroke "f" using {command down, option down}' > /dev/null 2>&1
nap 1
[ "$(fields)" = ", " ]
check "find and replace fields are empty" $? "$(fields)" || finish
record_start
app_start --offer "$FIXTURE"
START=$(now)

wait_for '^Showing ghost text for Replace' 30
check "ghost text offered on both fields" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tr '\n' ' ')" || finish
info "offer latency" "launch → ghost $(since "$START") s"
nap 1
shot ghost
[ "$(fields)" = ", " ]
check "ghost changes nothing by itself" $? "$(fields)"

if [ "$MODE" = tab ]; then
    press tab
    if wait_for '^Marker at stop 2 of 2$' 10; then
        info "first Tab moved the marker to Replace"
    else
        info "first Tab did not move the marker" "$(tail -1 "$LOG")"
    fi
    nap 0.4
    shot ghost-next
    [ "$(fields)" = ", " ] || info "first Tab wrote early" "$(fields)"
fi
press "$MODE"
KEY_TIME=$(now)
if [ "$MODE" = tab ]; then
    wait_for '^TextEdit: ' 15
    check "Tab applied the change" $?
    info "apply latency" "Tab → result $(since "$KEY_TIME") s"
    nap 0.15
    shot result
    grep -q '^TextEdit: .*Outcome(Verified)' "$LOG"
    check "Carry reports TextEdit verified" $? "$(grep '^TextEdit: ' "$LOG")"
else
    wait_for '^Dismissed$' 10
    check "Esc dismissed the offer" $?
fi
app_finish 10
shot after

if [ "$MODE" = tab ]; then
    [ "$(fields)" = "INV-2041, INV-2042" ]
    check "read back: Find and Replace filled" $? "$(fields)"
else
    FIELDS=$(fields)
    [ "$FIELDS" = ", " ] || [ -z "$FIELDS" ]
    check "read back: fields still empty after Esc (Esc also closes the find bar)" $? "$FIELDS"
    ! grep -q '^TextEdit: ' "$LOG"
    check "Carry applied nothing" $?
fi
[ "$(document_text)" = "$DOCUMENT" ]
check "read back: document text untouched" $? "$(document_text)"
textedit 'close every document saving no' > /dev/null

finish
