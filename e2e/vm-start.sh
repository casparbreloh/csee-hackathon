#!/bin/bash
set -eu

# shellcheck source=e2e/vmlib.sh
. "$(dirname "$0")/vmlib.sh"

vm_start "e2e/vm-start.sh"
echo "vm: $VM_NAME is running with $VM_SHARE at /Volumes/My Shared Files/carry (lock $VM_LOCK)"
