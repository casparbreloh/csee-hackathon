#!/bin/bash
set -u

SCENARIO=${1:-}
MODE=${2:-}
BIN=${3:-}
if [ -z "$SCENARIO" ] || [ -z "$MODE" ]; then
    echo "usage: e2e/vm.sh <scenario> <mode> [path-to-carry-desktop]" >&2
    exit 2
fi

# shellcheck source=e2e/vmlib.sh
. "$(dirname "$0")/vmlib.sh"

[ -f "$VM_ROOT/e2e/$SCENARIO.sh" ] || vm_die "no scenario e2e/$SCENARIO.sh"
if [ -z "$BIN" ]; then
    BIN=$VM_TARGET/debug/carry-desktop
    if [ ! -x "$BIN" ]; then
        (cd "$VM_ROOT" && cargo build --locked -p carry-desktop) || vm_die "cargo build failed"
    fi
fi
[ -x "$BIN" ] || vm_die "not executable: $BIN"

INPUT=$VM_TARGET/e2e/vm-input
if [ ! -x "$INPUT" ] || [ "$VM_ROOT/e2e/input.swift" -nt "$INPUT" ]; then
    mkdir -p "$(dirname "$INPUT")"
    swiftc -O -target arm64-apple-macos13.0 -o "$INPUT" "$VM_ROOT/e2e/input.swift" || vm_die "could not compile e2e/input.swift"
fi

RUN=$SCENARIO-$MODE-$(date +%Y%m%d-%H%M%S)
OUT=$VM_TARGET/e2e/vm/$RUN
STAGE=$VM_TARGET/e2e/vm/.stage-$RUN
GUEST=carry/run-$RUN
LIMIT=${E2E_VM_TIMEOUT:-600}
mkdir -p "$OUT" "$STAGE/e2e" "$STAGE/target/e2e" "$STAGE/bin"

cleanup() {
    [ -n "${E2E_VM_KEEP:-}" ] || vm_ssh "rm -rf $GUEST" < /dev/null 2>/dev/null
    rm -rf "$STAGE"
    vm_lock_release
}
trap cleanup EXIT
trap 'exit 130' INT TERM

cp "$VM_ROOT"/e2e/*.sh "$STAGE/e2e/"
cp "$INPUT" "$STAGE/target/e2e/input"
cp "$BIN" "$STAGE/bin/carry-desktop"
vm_load_key

[ -n "${E2E_VM_LOCK_HELD:-}" ] || vm_lock_acquire "${E2E_VM_OWNER:-e2e/vm.sh} $SCENARIO $MODE"

echo "vm: $RUN on $VM_NAME -> $OUT"
tar -C "$STAGE" -cf - . | vm_ssh "mkdir -p $GUEST && tar -xf - -C $GUEST" || vm_die "push to $VM_NAME failed"

vm_gui "$GUEST" E2E_PREBUILT=1 E2E_BIN="/Users/$VM_USER/$GUEST/bin/carry-desktop" \
    E2E_DISPLAY="${E2E_DISPLAY:-1}" E2E_RECORD_SECONDS="${E2E_RECORD_SECONDS:-60}" \
    bash ${E2E_VM_TRACE:+-x} "e2e/$SCENARIO.sh" "$MODE" > "$OUT/vm.log" 2>&1 &
PID=$!
tail -n +1 -f "$OUT/vm.log" &
TAIL=$!
START=$(date +%s)
CODE=
while kill -0 "$PID" 2>/dev/null; do
    if [ $(($(date +%s) - START)) -gt "$LIMIT" ]; then
        kill "$PID" 2>/dev/null
        vm_ssh "pkill -f run-$RUN" < /dev/null
        CODE=124
        break
    fi
    sleep 1
done
wait "$PID"
STATUS=$?
[ -n "$CODE" ] || CODE=$STATUS
sleep 0.3
kill "$TAIL" 2>/dev/null
wait "$TAIL" 2>/dev/null

vm_ssh "tar -cf - -C $GUEST/target/e2e --exclude ./input ." < /dev/null | tar -xf - -C "$OUT" || echo "vm: could not copy artifacts back" >&2
set -- "$OUT"/*/results.txt
if [ $# = 1 ] && [ -f "$1" ]; then
    inner=$(dirname "$1")
    mv "$inner"/* "$OUT"/ && rmdir "$inner"
fi
[ "$CODE" = 124 ] && echo "vm: timed out after ${LIMIT}s" | tee -a "$OUT/vm.log" >&2
echo "vm: exit $CODE, artifacts in $OUT"
exit "$CODE"
