#!/bin/bash
set -u

usage() {
    cat >&2 <<'EOF'
usage: e2e/soak.sh run <scenario> <runs-per-mode> <path-to-carry-desktop> [mode...]
       e2e/soak.sh summary <soak-dir>
EOF
    exit 2
}

# shellcheck source=e2e/vmlib.sh
. "$(dirname "$0")/vmlib.sh"

percentile() {
    sort -n | awk -v p="$1" '{ v[NR] = $1 } END { if (NR == 0) { print "-"; exit } i = int((p * NR + 99) / 100); if (i < 1) i = 1; print v[i] }'
}

latency() {
    local dirs=$1 pattern=$2
    tr ' ' '\n' <<< "$dirs" | while read -r dir; do
        [ -n "$dir" ] && sed -n "s/.*$pattern \([0-9.]*\) s.*/\1/p" "$dir/results.txt" 2>/dev/null
    done
}

summary() {
    local soak=$1 mode total pass dirs fails
    [ -f "$soak/runs.tsv" ] || vm_die "no runs.tsv in $soak"
    {
        echo "# Soak $(basename "$soak")"
        echo
        echo "| Mode | Runs | Pass | Pass rate | click→ghost p50 / p90 (s) | Tab→result p50 / p90 (s) |"
        echo "| --- | --- | --- | --- | --- | --- |"
        for mode in $(cut -f2 "$soak/runs.tsv" | sort -u); do
            total=$(awk -F'\t' -v m="$mode" '$2 == m' "$soak/runs.tsv" | wc -l | tr -d ' ')
            pass=$(awk -F'\t' -v m="$mode" '$2 == m && $3 == 0' "$soak/runs.tsv" | wc -l | tr -d ' ')
            dirs=$(awk -F'\t' -v m="$mode" '$2 == m { print $4 }' "$soak/runs.tsv" | tr '\n' ' ')
            local g50 g90 r50 r90
            g50=$(latency "$dirs" 'click → ghost' | percentile 50)
            g90=$(latency "$dirs" 'click → ghost' | percentile 90)
            r50=$(latency "$dirs" 'Tab → result' | percentile 50)
            r90=$(latency "$dirs" 'Tab → result' | percentile 90)
            echo "| $mode | $total | $pass | $((100 * pass / total))% | $g50 / $g90 | $r50 / $r90 |"
        done
        echo
        echo "## Failures by first failing check"
        echo
        fails=$(awk -F'\t' '$3 != 0' "$soak/runs.tsv")
        if [ -z "$fails" ]; then
            echo "None."
        else
            echo "| Mode | First failing check | Count | Example |"
            echo "| --- | --- | --- | --- |"
            while IFS=$'\t' read -r _ mode code dir; do
                local first
                first=$(grep -m1 '^FAIL' "$dir/results.txt" 2>/dev/null | sed -e 's/^FAIL  //' -e 's/  (.*//')
                [ -n "$first" ] || first="no checks failed, exit $code"
                [ -f "$dir/results.txt" ] || first="no results.txt, exit $code"
                printf '%s\t%s\t%s\n' "$mode" "$first" "$(basename "$dir")"
            done <<< "$fails" | sort | awk -F'\t' '{ k = $1 "\t" $2; n[k]++; if (!(k in ex)) ex[k] = $3 } END { for (k in n) { split(k, a, "\t"); printf "| %s | %s | %d | `%s` |\n", a[1], a[2], n[k], ex[k] } }' | sort
        fi
    } | tee "$soak/SUMMARY.md"
}

run() {
    local scenario=$1 per_mode=$2 bin=$3
    shift 3
    local modes=("$@")
    [ ${#modes[@]} -gt 0 ] || modes=(tab esc)
    local slot_runs=${E2E_SOAK_SLOT_RUNS:-10} slot_seconds=${E2E_SOAK_SLOT_SECONDS:-720} gap=${E2E_SOAK_GAP:-90}
    local soak=$VM_TARGET/e2e/soak/$scenario-$(date +%Y%m%d-%H%M%S)
    mkdir -p "$soak"
    : > "$soak/runs.tsv"
    local queue=() i mode
    for ((i = 1; i <= per_mode; i++)); do
        for mode in "${modes[@]}"; do queue+=("$mode"); done
    done
    trap vm_lock_release EXIT
    trap 'exit 130' INT TERM
    local next=0 slot=0 started in_slot out dir code
    while [ "$next" -lt ${#queue[@]} ]; do
        slot=$((slot + 1))
        vm_lock_acquire "${E2E_VM_OWNER:-e2e/soak.sh} $scenario slot $slot"
        started=$(date +%s)
        in_slot=0
        echo "soak: slot $slot holds the VM lock"
        while [ "$next" -lt ${#queue[@]} ] && [ "$in_slot" -lt "$slot_runs" ] && [ $(($(date +%s) - started)) -lt "$slot_seconds" ]; do
            mode=${queue[$next]}
            next=$((next + 1))
            in_slot=$((in_slot + 1))
            echo "soak: run $next/${#queue[@]} $scenario $mode"
            out=$(E2E_VM_LOCK_HELD=1 "$VM_ROOT/e2e/vm.sh" "$scenario" "$mode" "$bin" 2>&1)
            code=$?
            dir=$(sed -n 's/^vm: exit .*, artifacts in //p' <<< "$out" | tail -1)
            [ -n "$dir" ] || { dir=$soak/missing-$next; mkdir -p "$dir"; printf '%s\n' "$out" > "$dir/vm.log"; }
            printf '%s\t%s\t%s\t%s\n' "$next" "$mode" "$code" "$dir" >> "$soak/runs.tsv"
            if [ "$code" = 0 ] && [ -z "${E2E_SOAK_KEEP_ALL:-}" ]; then
                find "$dir" -maxdepth 1 \( -name recording.mov -o \( -name '*.png' ! -name '*-window.png' \) \) -delete
            fi
            echo "soak: $mode exit $code $(grep -c '^PASS' "$dir/results.txt" 2>/dev/null) pass $(grep -c '^FAIL' "$dir/results.txt" 2>/dev/null) fail"
        done
        vm_lock_release
        echo "soak: slot $slot released the VM lock after $(($(date +%s) - started))s"
        [ "$next" -lt ${#queue[@]} ] && sleep "$gap"
    done
    summary "$soak"
}

case ${1:-} in
    run) [ $# -ge 4 ] || usage; shift; run "$@" ;;
    summary) [ $# = 2 ] || usage; summary "$2" ;;
    *) usage ;;
esac
