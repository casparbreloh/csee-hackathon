#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
export PATH="$temp:$PATH" CARRY_BIN="$temp/carry"

cat > "$temp/swiftc" <<'SWIFT'
#!/usr/bin/env bash
while [ "$1" != -o ]; do shift; done
printf '%s\n' '#!/usr/bin/env bash' 'echo "$3" > "$1"' > "$2"
chmod +x "$2"
SWIFT
cat > "$temp/textutil" <<'TEXT'
#!/usr/bin/env bash
cp "$5" "$7"
TEXT
cat > "$CARRY_BIN" <<'CLI'
#!/usr/bin/env bash
set -euo pipefail
if [ "$1" = --ask ]; then
    job=$(dirname "$3")/job
    mkdir "$job"
    echo "Job $job"
    if [[ "$2" == *Send ]]; then
        read -r gate
        if [ "$gate" = n ]; then
            echo "Waiting for you: Send? ⇥ / Esc [y/N] Gate: stop"
            echo '{"error":"Stopped. Nothing claimed.","operated":{"finished":false}}' > "$job/result.json"
            echo "Result: 0 changes, verified false, guest 1 ms"
            if [ "$CASE" = changed ]; then echo '{}' > "$3/requests-form/R-301.json"; fi
            exit 0
        fi
        if [ "$CASE" != bypass ]; then echo "Waiting for you: Send? ⇥ / Esc [y/N] Gate: continue"; fi
        touch "$job/send"
    fi
    if [ "$CASE" = disconnected ]; then echo "guest wrote no result"; exit 1; fi
    if [ "$CASE" != missing ]; then
        echo '{"operated":{"finished":true},"diff":[{}]}' > "$job/result.json"
    fi
    echo "Result: 3 changes, verified true, guest 1 ms"
    exit 0
fi
[ "$1" = --background-apply ]
cd "$2/../Paperwork"
if [ -d Inbox ]; then
    for n in 1 2 3; do mv "Inbox/Scan-0$n.pdf" "Invoices/INV-410$n.pdf"; done
    if [ "$CASE" = swapped ]; then cp Invoices/INV-4101.pdf Invoices/INV-4102.pdf; fi
    if [ "$CASE" = clobbered ]; then echo broken > Invoices/INV-4000.pdf; fi
else
    status=Draft
    if [ -f "$2/send" ]; then status=Sent; fi
    if [ "$CASE" = wrong ]; then status=Draft; fi
    printf '{"Request":"R-301","Supplier":"Heron Paper","Category":"Stationery","Owner":"Wren Ashby","Status":"%s"}\n' "$status" > requests-form/R-301.json
fi
if [ -d Inbox ]; then echo "All 3 changes verified"; else echo Verified; fi
CLI
chmod +x "$temp/swiftc" "$temp/textutil" "$CARRY_BIN"

check() {
    local case_dir="$temp/$1" expected=$2 actual=pass
    mkdir -p "$case_dir/e2e"
    cp "$root/e2e/computer-use.sh" "$case_dir/e2e/"
    CASE=$1 bash "$case_dir/e2e/computer-use.sh" "$3" "${4:-y}" > "$case_dir/log" 2>&1 || actual=fail
    if [ "$expected" != "$actual" ] || ! grep -Fq "$5" "$case_dir/log"; then
        cat "$case_dir/log"
        echo "$1 expected $expected, got $actual" >&2
        exit 1
    fi
    echo "ok $1"
}

check invoices pass scans y "read-back verified"
check swapped fail scans y "unexpected files"
check clobbered fail scans y "unexpected files"
check saved pass form y "read-back verified"
check approved pass send y "read-back verified"
check refused pass send n "read-back verified"
check changed fail send n "unexpected files"
check wrong fail send y "unexpected form contents"
check bypass fail send y "missing Send approval"
check missing fail form y "missing job result"
check disconnected fail scans y "ask failed"
