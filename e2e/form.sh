#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | esc | shift-tab | stale) ;;
    *) echo "usage: e2e/form.sh tab|esc|shift-tab|stale" >&2; exit 2 ;;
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

check_fields() {
    local actual
    actual=$(fields)
    if [ "$actual" = "$1" ]; then
        check "$2" 0 "$actual"
    else
        check "$2" 1 "$actual"
    fi
}

e2e_start "form-$MODE"
textedit 'close every document saving no' > /dev/null
textedit "make new document with properties {text:\"$DOCUMENT\"}" > /dev/null
textedit 'activate' > /dev/null
nap 1
osascript -e 'tell application "System Events" to keystroke "f" using {command down, option down}' > /dev/null 2>&1
nap 1
check_fields ", " "find and replace fields are empty" || finish
record_start
app_start --offer "$FIXTURE"
START=$(now)

wait_for '^Showing ghost text for Replace' 30 && grep -q '^Showing ghost text for Find' "$LOG"
check "ghost text offered on both fields" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tr '\n' ' ')" || finish
info "offer latency" "launch → ghost $(since "$START") s"
nap 1
shot ghost
check_fields ", " "ghost changes nothing by itself" || finish

case $MODE in
    stale)
        osascript -e 'tell application "System Events" to tell process "TextEdit" to set value of text field 2 of scroll area 1 of window 1 to "Keep me"' > /dev/null
        check_fields ", Keep me" "second field edited before Tab" || finish
        press tab
        wait_for '^TextEdit: .*Outcome\(ContextChanged\)' 15
        check "one stale field blocks the whole form" $? "$(grep '^TextEdit: ' "$LOG")"
        ;;
    tab)
        KEY_TIME=$(now)
        press tab
        wait_for '^TextEdit: .*Outcome\(Verified\)' 15
        check "One Tab verified both fields" $? "$(grep '^TextEdit: ' "$LOG")"
        info "apply latency" "Tab → result $(since "$KEY_TIME") s"
        nap 0.15
        shot result
        ;;
    esc)
        press esc
        wait_for '^Dismissed$' 10
        check "Esc dismissed the offer" $?
        ;;
    shift-tab)
        "$E2E_INPUT" key 48 shift
        wait_for '^Interrupted$' 10
        check "Shift-Tab interrupted the offer" $?
        ;;
esac
app_finish 10
shot after

case $MODE in
    tab) check_fields "INV-2041, INV-2042" "read back: Find and Replace filled" ;;
    stale) check_fields ", Keep me" "read back: user's edit preserved and Find untouched" ;;
    shift-tab) check_fields ", " "read back: Shift-Tab left both fields empty" ;;
    esc)
        case $(fields) in
            ", " | "") check "Esc left fields empty or closed the find bar" 0 ;;
            *) check "Esc left fields empty or closed the find bar" 1 ;;
        esac
        ;;
esac
if [ "$MODE" = esc ] || [ "$MODE" = shift-tab ]; then
    ! grep -q '^TextEdit: ' "$LOG"
    check "Carry applied nothing" $?
fi
if [ "$(document_text)" = "$DOCUMENT" ]; then
    check "read back: document text untouched" 0
else
    check "read back: document text untouched" 1 "$(document_text)"
fi
textedit 'close every document saving no' > /dev/null

finish
