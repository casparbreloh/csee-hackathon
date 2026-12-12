#!/bin/bash
set -u

MODE=${1:-}
case $MODE in
    tab | esc) ;;
    *) echo "usage: e2e/text.sh tab|esc" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURE=$E2E_ROOT/crates/agent/tests/fixtures/textedit-reminder.json
EXPECTED=$(printf 'Hi Dana,\n\nA friendly reminder that invoice INV-2041 for 1,240.00 EUR was due on 3 December. Could you confirm when payment is scheduled?\n\nThanks,\nAlex')

textedit() { osascript -e "tell application \"TextEdit\" to $1" 2>&1; }
document_text() { textedit 'get text of front document' | tr -d '\r'; }

e2e_start "text-$MODE"
textedit 'close every document saving no' > /dev/null
textedit 'make new document' > /dev/null
textedit 'activate' > /dev/null
nap 1
[ -z "$(document_text)" ]
check "empty TextEdit document" $? || finish
record_start
app_start --offer "$FIXTURE"
START=$(now)

wait_for '^Showing ghost text for Body' 30
check "ghost text offered" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tail -1)" || finish
info "offer latency" "launch → ghost $(since "$START") s"
nap 1
shot ghost
[ -z "$(document_text)" ]
check "ghost changes nothing by itself" $?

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
    grep -q '^Verified in TextEdit$' "$LOG"
    check "receipt: Verified in TextEdit" $?
else
    wait_for '^Dismissed$' 10
    check "Esc dismissed the offer" $?
fi
app_finish 10
shot after

TEXT=$(document_text)
if [ "$MODE" = tab ]; then
    [ "$TEXT" = "$EXPECTED" ]
    check "read back: document holds the reminder" $? "$(printf '%s' "$TEXT" | head -1)"
else
    [ -z "$TEXT" ]
    check "read back: document still empty after Esc" $? "$TEXT"
    ! grep -q '^TextEdit: ' "$LOG"
    check "Carry applied nothing" $?
fi
textedit 'close every document saving no' > /dev/null

finish
