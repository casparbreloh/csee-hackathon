# shellcheck shell=bash

VM_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VM_TARGET=${CARGO_TARGET_DIR:-$VM_ROOT/target}
VM_NAME=${E2E_VM:-carry-play}
VM_USER=${E2E_VM_USER:-admin}
VM_UID=${E2E_VM_UID:-501}
VM_COMMON=$(git -C "$VM_ROOT" rev-parse --path-format=absolute --git-common-dir 2>/dev/null)
VM_LOCK=${E2E_VM_LOCK:-${CARRY_VM_LOCK:-${VM_COMMON:+$(dirname "$VM_COMMON")/target/vm.lock}}}
VM_LOCK=${VM_LOCK:-$VM_TARGET/vm.lock}
VM_SHARE=${CARRY_WORK:-$HOME/CarryWork}
VM_LOCK_LINE=
VM_SSH_OPTS=(-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR
    -o ConnectTimeout=5 -o ServerAliveInterval=15 -o ServerAliveCountMax=4)

vm_die() { echo "vm: $*" >&2; exit 2; }

vm_ip() { tart ip --wait 120 "$VM_NAME"; }

vm_ssh() {
    local ip
    ip=$(vm_ip) || vm_die "no IP for VM $VM_NAME"
    ssh "${VM_SSH_OPTS[@]}" "$VM_USER@$ip" "$@"
}

vm_gui() {
    local dir=$1 quoted
    shift
    printf -v quoted '%q ' "$@"
    printf '%s\n' "${OPENAI_API_KEY:-}" "${CARRY_MODEL:-}" | vm_ssh "read -r k; read -r m; cd $dir || exit 2; set --; \
[ -n \"\$k\" ] && set -- \"\$@\" OPENAI_API_KEY=\"\$k\"; [ -n \"\$m\" ] && set -- \"\$@\" CARRY_MODEL=\"\$m\"; \
exec sudo -n launchctl asuser $VM_UID sudo -n -u $VM_USER env HOME=/Users/$VM_USER \"\$@\" $quoted"
}

vm_load_key() {
    [ -n "${OPENAI_API_KEY:-}" ] && return 0
    local env_file model=${CARRY_MODEL:-}
    for env_file in "$VM_ROOT/.env" "$(git -C "$VM_ROOT" rev-parse --path-format=absolute --git-common-dir 2>/dev/null)/../.env"; do
        [ -f "$env_file" ] || continue
        set -a
        # shellcheck disable=SC1090
        . "$env_file"
        set +a
        [ -n "$model" ] && CARRY_MODEL=$model
        [ -n "${OPENAI_API_KEY:-}" ] && return 0
    done
    echo "vm: OPENAI_API_KEY is not set and no .env provides it" >&2
}

vm_lock_age() {
    local stamp
    stamp=$(stat -f %m "$VM_LOCK/owner" 2>/dev/null || stat -f %m "$VM_LOCK" 2>/dev/null) || { echo 0; return; }
    echo $(($(date +%s) - stamp))
}

vm_lock_acquire() {
    local who=$1 waited=0 limit=${E2E_VM_LOCK_WAIT:-3600} stale=${E2E_VM_LOCK_STALE:-1800} noted=
    until mkdir "$VM_LOCK" 2>/dev/null; do
        if [ "$(vm_lock_age)" -gt "$stale" ]; then
            echo "vm: taking over stale lock: $(head -1 "$VM_LOCK/owner" 2>/dev/null)" >&2
            mv "$VM_LOCK" "$VM_LOCK.stale.$$" 2>/dev/null && rm -rf "$VM_LOCK.stale.$$"
            continue
        fi
        [ "$waited" -ge "$limit" ] && vm_die "VM lock still held after ${limit}s: $(head -1 "$VM_LOCK/owner" 2>/dev/null)"
        [ -n "$noted" ] || echo "vm: waiting for lock held by: $(head -1 "$VM_LOCK/owner" 2>/dev/null)" >&2
        noted=1
        sleep 3
        waited=$((waited + 3))
    done
    VM_LOCK_LINE="$who pid $$ since $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "$VM_LOCK_LINE" > "$VM_LOCK/owner"
}

vm_lock_release() {
    [ -n "$VM_LOCK_LINE" ] || return 0
    [ "$(head -1 "$VM_LOCK/owner" 2>/dev/null)" = "$VM_LOCK_LINE" ] && rm -rf "$VM_LOCK"
    VM_LOCK_LINE=
}

vm_running() {
    tart list --format json | python3 -c 'import json, sys; sys.exit(0 if any(m["Name"] == sys.argv[1] and m["Running"] for m in json.load(sys.stdin)) else 1)' "$VM_NAME"
}

vm_shared() { vm_ssh "test -d '/Volumes/My Shared Files/carry/jobs'" < /dev/null; }

vm_start() {
    mkdir -p "$VM_SHARE/jobs"
    if vm_running && vm_shared; then
        return 0
    fi
    local held=$VM_LOCK_LINE
    [ -n "$held" ] || vm_lock_acquire "${1:-e2e/vm-start.sh}"
    if ! { vm_running && vm_shared; }; then
        vm_running && tart stop "$VM_NAME"
        nohup tart run "$VM_NAME" --no-graphics --dir="carry:$VM_SHARE" > "$(dirname "$VM_LOCK")/$VM_NAME.log" 2>&1 &
        local waited=0
        until vm_shared 2>/dev/null; do
            [ "$waited" -ge 180 ] && vm_die "$VM_NAME did not come back with the shared folder"
            sleep 2
            waited=$((waited + 2))
        done
    fi
    [ -n "$held" ] || vm_lock_release
}
