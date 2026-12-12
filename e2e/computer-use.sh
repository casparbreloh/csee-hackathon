#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SCENARIO=${1:-}
GATE=${2:-y}
OUT=$ROOT/target/e2e/computer-use
BIN=${CARRY_BIN:-$ROOT/target/debug/carry-desktop}
STAMP=$(date +%Y%m%d-%H%M%S)
RUN=$OUT/$SCENARIO-$STAMP
WORK=$RUN/Paperwork
FORM_GOAL="do: fill the Supplier, Category and Owner fields of the form in requests-form for R-301 from the note R-301, then press Save"
SEND_GOAL="do: fill the Supplier, Category and Owner fields of the form in requests-form for R-301 from the note R-301, press Save, then press Send"
SCANS_GOAL="do: rename the three scans in Inbox to their invoice numbers and move them to Invoices"

die() { echo "computer-use: $*" >&2; exit 2; }
[ -x "$BIN" ] || die "build carry-desktop first ($BIN)"

app() {
    local bundle="$WORK/Requests Form.app"
    mkdir -p "$bundle/Contents/MacOS"
    swiftc -O -target arm64-apple-macos14 -o "$bundle/Contents/MacOS/RequestsForm" "$ROOT/e2e/mailform.swift"
    cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>RequestsForm</string>
<key>CFBundleIdentifier</key><string>dev.carry.fictional.requests-form</string>
<key>CFBundleName</key><string>Requests Form</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
}

form() {
    mkdir -p "$WORK/requests-form"
    app
    printf 'R-301 · request note\n\nSupplier: Heron Paper\nCategory: Stationery\nOwner: Wren Ashby\n' > "$RUN/note.txt"
    textutil -convert rtf -fontsize 28 "$RUN/note.txt" -output "$WORK/R-301.rtf"
    rm -f "$RUN/note.txt"
    printf '{\n  "Request": "R-301",\n  "Supplier": "",\n  "Category": "",\n  "Owner": "",\n  "Status": "Draft"\n}\n' \
        > "$WORK/requests-form/R-301.json"
}

scans() {
    mkdir -p "$WORK/Inbox" "$WORK/Invoices"
    local scan=$RUN/scan
    swiftc -O -o "$scan" "$ROOT/e2e/scan.swift"
    "$scan" "$WORK/Inbox/Scan-01.pdf" INVOICE INV-4101 "Heron Paper · fictional"
    "$scan" "$WORK/Inbox/Scan-02.pdf" INVOICE INV-4102 "Lark Inks · fictional"
    "$scan" "$WORK/Inbox/Scan-03.pdf" INVOICE INV-4103 "Moth Wax · fictional"
    "$scan" "$WORK/Invoices/INV-4000.pdf" INVOICE INV-4000 "Older · fictional"
    rm -f "$scan"
}

mkdir -p "$WORK"
case $SCENARIO in
    form) form; GOAL=$FORM_GOAL ;;
    send) form; GOAL=$SEND_GOAL ;;
    scans) scans; GOAL=$SCANS_GOAL ;;
    *) die "usage: e2e/computer-use.sh form|send [y|n]|scans" ;;
esac

echo "computer-use: $SCENARIO -> $RUN"
before=$(cd "$WORK" && find . -type f -not -path './Requests Form.app/*' | sort)
started=$(date +%s)
printf '%s\n' "$GATE" "$GATE" "$GATE" | "$BIN" --ask "$GOAL" "$WORK" 2>&1 | tee "$RUN/ask.log" || true
echo "computer-use: ask took $(( $(date +%s) - started )) s" | tee -a "$RUN/ask.log"
job=$(sed -n 's/^Job //p' "$RUN/ask.log" | head -1)
[ -n "$job" ] || die "no job started"
if [ -f "$job/screen.jpg" ]; then
    if [ "$(sips -g pixelWidth "$job/screen.jpg" | awk '/pixelWidth/ {print $2}')" = 1280 ]; then
        sips --cropToHeightWidth 720 1080 --cropOffset 0 200 "$job/screen.jpg" --out "$RUN/screen.jpg" > /dev/null
    else
        cp "$job/screen.jpg" "$RUN/screen.jpg"
    fi
fi
cp "$job/result.json" "$RUN/result.json" 2>/dev/null || true
cp "$job/progress.ndjson" "$RUN/progress.ndjson" 2>/dev/null || true
if grep -q '^Result: .* verified true' "$RUN/ask.log"; then
    printf 'y\n' | "$BIN" --background-apply "$job" 2>&1 | tee "$RUN/apply.log"
else
    echo "computer-use: nothing verified, nothing to apply" | tee "$RUN/apply.log"
fi
after=$(cd "$WORK" && find . -type f -not -path './Requests Form.app/*' | sort)
{
    echo "before:"; echo "$before"
    echo "after:"; echo "$after"
    [ -f "$WORK/requests-form/R-301.json" ] && { echo "form:"; cat "$WORK/requests-form/R-301.json"; }
} | tee "$RUN/readback.txt"
