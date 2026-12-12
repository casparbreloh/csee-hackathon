#!/bin/bash
set -u

MODE=${1:-}
CASE=${2:-take}
case $MODE in
    tab | esc | stale | suggest) ;;
    *) echo "usage: e2e/file.sh tab|esc|stale|suggest [take|lease]" >&2; exit 2 ;;
esac

# shellcheck source=e2e/lib.sh
. "$(dirname "$0")/lib.sh"

FIXTURES=$E2E_ROOT/crates/desktop/tests/fixtures
case $CASE in
    take)
        FIXTURE=$FIXTURES/finder-take.json
        ROUTINE=$FIXTURES/routine-finder.json
        NAME=Take-23.wav
        FROM=Imports
        TO=Voices
        CONTENT="Fictional interview take 23"
        ;;
    lease)
        FIXTURE=$FIXTURES/finder-lease.json
        ROUTINE=
        NAME="Lease 14 Elm St.pdf"
        FROM=Inbox/Contracts
        TO=Signed/2026
        CONTENT="Fictional lease for 14 Elm St"
        ;;
    *) echo "usage: e2e/file.sh tab|esc|stale|suggest [take|lease]" >&2; exit 2 ;;
esac
if [ "$MODE" = suggest ] && [ -z "$ROUTINE" ]; then
    echo "e2e/file.sh: no routine fixture for $CASE" >&2
    exit 2
fi

finder() { osascript -e 'on run argv' -e 'tell application "Finder"' -e "$1" -e 'end tell' -e 'end run' "${@:2}" 2>&1; }
finder_selection() { finder 'POSIX path of (item 1 of (get selection) as alias)'; }
finder_close_folder() { finder 'repeat with w in (get every Finder window whose name is item 1 of argv)
close w
end repeat' "$1" > /dev/null; }

e2e_start "file-$CASE-$MODE"
finder_close_folder "${FROM##*/}"
finder_close_folder "${TO##*/}"
ROOT=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/carry-files.XXXXXX")" && pwd -P)
SOURCE=$ROOT/$FROM/$NAME
DEST=$ROOT/$TO/$NAME
mkdir -p "$ROOT/$FROM" "$ROOT/$TO"
printf '%s\n' "$CONTENT" > "$SOURCE"
INODE=$(stat -f %i "$SOURCE")
[ -f "$SOURCE" ] && [ ! -e "$DEST" ]
check "$NAME starts in $FROM" $? "$ROOT" || finish

finder 'reveal (POSIX file (item 1 of argv) as alias)
activate' "$SOURCE" > /dev/null
nap 1.5
SELECTED=$(finder_selection)
[ "$SELECTED" = "$SOURCE" ] && [ "$(frontmost_bundle)" = com.apple.finder ]
check "Finder shows $NAME selected" $? "$SELECTED" || finish
record_start
export CARRY_FILE_ROOT=$ROOT
if [ "$MODE" = suggest ]; then
    app_start --suggest "$ROUTINE"
    SHOWN="^Offer · Finder · \"$NAME\" · \"$FROM\" → \"$TO\""
else
    app_start --offer "$FIXTURE"
    SHOWN="^Showing file move $NAME · $FROM → $TO"
fi
START=$(now)

wait_for "$SHOWN" 30
check "offer shown for Finder" $? "$(grep -E 'Showing|Skipping|Error|Could not' "$LOG" | tail -1)" || finish
info "offer latency" "launch → offer $(since "$START") s"
nap 1
shot ghost
[ -f "$SOURCE" ] && [ ! -e "$DEST" ]
check "offer moves nothing by itself" $?

if [ "$MODE" = stale ]; then
    printf 'Edited after the offer\n' >> "$SOURCE"
    [ "$(stat -f %i "$SOURCE")" = "$INODE" ]
    check "$NAME edited in place after the offer" $?
fi

KEY_TIME=$(now)
case $MODE in
    tab | stale | suggest) press tab ;;
    esc) press esc ;;
esac
case $MODE in
    tab | stale | suggest)
        wait_for '^Finder: ' 15
        check "Tab handled" $? "$(tail -1 "$LOG")"
        info "apply latency" "Tab → result $(since "$KEY_TIME") s"
        nap 0.15
        shot result
        ;;
    esc)
        wait_for '^Dismissed$' 10
        check "Esc dismissed the offer" $?
        ;;
esac
app_finish 10
shot after

case $MODE in
    tab | suggest)
        grep -q '^Finder: .*Outcome(Verified)' "$LOG"
        check "Carry reports Finder verified" $? "$(grep '^Finder: ' "$LOG")"
        grep -q '^Verified in Finder$' "$LOG"
        check "receipt: Verified in Finder" $?
        [ ! -e "$SOURCE" ] && [ -f "$DEST" ]
        check "read back: $NAME only in $TO" $?
        [ "$(stat -f %i "$DEST" 2> /dev/null)" = "$INODE" ] && [ "$(cat "$DEST" 2> /dev/null)" = "$CONTENT" ]
        check "read back: same file, content intact" $?
        [ "$(finder_selection)" = "$DEST" ]
        check "Finder shows $NAME in $TO" $? "$(finder_selection)"
        ;;
    stale)
        grep -q '^Finder: .*Outcome(ContextChanged)' "$LOG"
        check "Carry reports the move as stale" $? "$(grep '^Finder: ' "$LOG")"
        grep -q '^Something changed. Nothing was done.$' "$LOG"
        check "receipt: nothing was done" $?
        [ -f "$SOURCE" ] && [ ! -e "$DEST" ]
        check "read back: edited file stayed in $FROM" $?
        ;;
    esc)
        [ -f "$SOURCE" ] && [ ! -e "$DEST" ] && [ "$(cat "$SOURCE")" = "$CONTENT" ]
        check "read back: $NAME still in $FROM after Esc" $?
        ! grep -q '^Finder: ' "$LOG"
        check "Carry applied nothing" $?
        ;;
esac
finder_close_folder "${FROM##*/}"
finder_close_folder "${TO##*/}"
rm -rf "$ROOT"

finish
