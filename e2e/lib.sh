# shellcheck shell=bash

E2E_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
E2E_INPUT=${E2E_INPUT:-$E2E_ROOT/target/e2e/input}
NUMBERS_ID=com.apple.Numbers

PASS_COUNT=0
FAIL_COUNT=0
SCENARIO=
RUN_DIR=
LOG=
RESULTS=
APP_PID=
REC_PID=
DISPLAY_INDEX=${E2E_DISPLAY:-}
DISPLAY_X=0
DISPLAY_Y=0
DISPLAY_SCALE=1
DISPLAY_FOUND=
WIN_X=
WIN_Y=
WIN_W=
WIN_H=
SELECTION=
CLICKS=0
CLICKED_AT=
CLICK_TIME=

now() { perl -MTime::HiRes=time -e 'printf "%.2f", time'; }
nap() { perl -e "select(undef, undef, undef, $1)"; }
since() { awk -v now="$(now)" -v start="$1" 'BEGIN { printf "%.2f", now - start }'; }
over() { awk -v now="$(now)" -v start="$1" -v limit="$2" 'BEGIN { exit !(now - start > limit) }'; }
die() { echo "e2e: $*" >&2; exit 2; }

e2e_start() {
    SCENARIO=$1
    RUN_DIR=$E2E_ROOT/target/e2e/$SCENARIO-$(date +%Y%m%d-%H%M%S)
    mkdir -p "$RUN_DIR"
    LOG=$RUN_DIR/carry.log
    RESULTS=$RUN_DIR/results.txt
    : > "$RESULTS"
    : > "$LOG"
    load_env
    ensure_input
    ensure_bin
    trap e2e_cleanup EXIT
    trap 'exit 130' INT TERM
    echo "e2e: $SCENARIO -> $RUN_DIR"
}

load_env() {
    [ -f "$E2E_ROOT/.env" ] || return 0
    local shell_env
    shell_env=$(export -p | sed 's/^declare -x /export /')
    set -a
    # shellcheck disable=SC1091
    . "$E2E_ROOT/.env"
    set +a
    eval "$shell_env" 2> /dev/null
}

ensure_input() {
    if [ -n "${E2E_PREBUILT:-}" ]; then
        [ -x "$E2E_INPUT" ] || die "E2E_INPUT is not executable: $E2E_INPUT"
        return 0
    fi
    if [ ! -x "$E2E_INPUT" ] || [ "$E2E_ROOT/e2e/input.swift" -nt "$E2E_INPUT" ]; then
        mkdir -p "$(dirname "$E2E_INPUT")"
        swiftc -O -o "$E2E_INPUT" "$E2E_ROOT/e2e/input.swift" || die "could not compile e2e/input.swift"
    fi
}

ensure_bin() {
    if [ -z "${E2E_BIN:-}" ]; then
        [ -z "${E2E_PREBUILT:-}" ] || die "E2E_BIN must be set when E2E_PREBUILT is set"
        E2E_BIN=$E2E_ROOT/target/debug/carry-desktop
        if [ ! -x "$E2E_BIN" ]; then
            (cd "$E2E_ROOT" && cargo build --locked -p carry-desktop) || die "cargo build failed"
        fi
    fi
    [ -x "$E2E_BIN" ] || die "E2E_BIN is not executable: $E2E_BIN"
}

record() {
    echo "$1  $2${3:+  ($3)}" >> "$RESULTS"
    echo "$1  $2${3:+  ($3)}"
}

check() {
    local name=$1 status=$2 detail=${3:-}
    if [ "$status" = 0 ]; then
        record PASS "$name" "$detail"
        PASS_COUNT=$((PASS_COUNT + 1))
        return 0
    fi
    record FAIL "$name" "$detail"
    FAIL_COUNT=$((FAIL_COUNT + 1))
    return 1
}

info() { record INFO "$1" "${2:-}"; }

app_start() {
    "$E2E_BIN" "$@" > "$LOG" 2>&1 &
    APP_PID=$!
}

app_running() { [ -n "$APP_PID" ] && kill -0 "$APP_PID" 2>/dev/null; }

wait_for() {
    local pattern=$1 limit=$2 start
    start=$(now)
    until grep -q -E "$pattern" "$LOG" 2>/dev/null; do
        if ! app_running; then
            grep -q -E "$pattern" "$LOG" 2>/dev/null
            return
        fi
        over "$start" "$limit" && return 1
        nap 0.1
    done
}

app_finish() {
    local limit=${1:-10} start code
    start=$(now)
    while app_running && ! over "$start" "$limit"; do nap 0.1; done
    if app_running; then
        kill "$APP_PID" 2>/dev/null
        wait "$APP_PID" 2>/dev/null
        APP_PID=
        check "app exited" 1 "killed after ${limit}s"
        return
    fi
    wait "$APP_PID"
    code=$?
    APP_PID=
    check "app exited cleanly" "$code" "exit $code"
}

display_index() { echo "${DISPLAY_INDEX:-1}"; }

record_start() {
    [ -n "$REC_PID" ] && return 0
    "$E2E_INPUT" record "$(display_index)" "$RUN_DIR/recording.mov" "${E2E_RECORD_SECONDS:-60}" > /dev/null 2> "$RUN_DIR/recording.log" &
    REC_PID=$!
    nap 1
}

record_stop() {
    [ -n "$REC_PID" ] || return 0
    local start
    start=$(now)
    kill -INT "$REC_PID" 2>/dev/null
    while kill -0 "$REC_PID" 2>/dev/null && ! over "$start" 10; do nap 0.2; done
    kill "$REC_PID" 2>/dev/null
    wait "$REC_PID" 2>/dev/null
    REC_PID=
}

shot() {
    screencapture -x -D "$(display_index)" "$RUN_DIR/$1.png"
    crop_window "$1"
}

crop_window() {
    local src=$RUN_DIR/$1.png
    [ -f "$src" ] && [ -n "$DISPLAY_FOUND" ] && [ -n "$WIN_X" ] || return 0
    [ "$(display_index)" = "$DISPLAY_FOUND" ] || return 0
    local h w y x
    read -r h w y x <<< "$(awk -v s="$DISPLAY_SCALE" -v x="$((WIN_X - DISPLAY_X))" -v y="$((WIN_Y - DISPLAY_Y))" \
        -v w="$WIN_W" -v h="$WIN_H" 'BEGIN { printf "%d %d %d %d", h * s, w * s, y * s, x * s }')"
    sips -c "$h" "$w" --cropOffset "$y" "$x" "$src" --out "$RUN_DIR/$1-window.png" > /dev/null 2>&1
}

press() { "$E2E_INPUT" "$1"; }

click() { "$E2E_INPUT" click "$1" "$2"; }

frontmost_bundle() {
    osascript -e 'tell application "System Events" to get bundle identifier of first process whose frontmost is true' 2>&1
}

numbers() { osascript -e "tell application id \"$NUMBERS_ID\" to $1" 2>&1; }

numbers_close_all() { numbers 'close every document saving no' > /dev/null; }

numbers_cell() {
    numbers "tell front document to tell sheet \"$1\" to tell table \"$2\" to get value of cell \"$3\""
}

numbers_range() {
    numbers "tell front document to tell sheet \"$1\" to tell table \"$2\" to get value of every cell of range \"$3\""
}

numbers_selection() {
    numbers 'tell front document to tell active sheet to tell table 1 to get name of selection range'
}

numbers_window() {
    local bounds
    bounds=$(osascript -e "tell application \"System Events\" to tell (first process whose bundle identifier is \"$NUMBERS_ID\") to get {position, size} of front window" 2>/dev/null | tr -d ',')
    read -r WIN_X WIN_Y WIN_W WIN_H <<< "$bounds"
    [ -n "${WIN_H:-}" ] || return 1
    local where
    where=$("$E2E_INPUT" display $((WIN_X + WIN_W / 2)) $((WIN_Y + WIN_H / 2))) || return 0
    read -r DISPLAY_FOUND DISPLAY_X DISPLAY_Y DISPLAY_SCALE <<< "$where"
    [ -n "$DISPLAY_INDEX" ] || DISPLAY_INDEX=$DISPLAY_FOUND
}

numbers_select() {
    local cell=$1 x=$2 y=$3
    CLICKED_AT="$x,$y"
    for CLICKS in 1 2 3; do
        click "$x" "$y"
        CLICK_TIME=$(now)
        nap 0.5
        SELECTION=$(numbers_selection)
        [ "$SELECTION" = "$cell:$cell" ] && return 0
    done
    return 1
}

finder_close_matching() {
    osascript -e 'on run {needle}' -e 'tell application "Finder"' \
        -e 'repeat with w in (get every Finder window whose name contains needle)' -e 'close w' -e 'end repeat' \
        -e 'end tell' -e 'end run' "$1" > /dev/null 2>&1
}

e2e_cleanup() {
    if app_running; then
        kill "$APP_PID" 2>/dev/null
        wait "$APP_PID" 2>/dev/null
    fi
    record_stop
}

finish() {
    [ "$FAIL_COUNT" = 0 ] || shot failure
    e2e_cleanup
    local total=$((PASS_COUNT + FAIL_COUNT))
    echo "== $SCENARIO: $PASS_COUNT passed, $FAIL_COUNT failed  ($RUN_DIR)" | tee -a "$RESULTS"
    echo "--- app log"
    cat "$LOG"
    [ "$FAIL_COUNT" = 0 ] && [ "$total" -gt 0 ] && exit 0
    exit 1
}
