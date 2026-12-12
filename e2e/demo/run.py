"""Start one Carry session on a fresh fictional purchase desk."""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import generate

ROOT = Path(__file__).resolve().parents[2]
CONFIG = "e2e/demo/live/combined.json"


def check_desktop():
    if sys.platform != "darwin":
        sys.exit("Carry Desktop needs macOS. Try --dry-run to inspect the fictional sample.")
    result = subprocess.run(
        ["/usr/bin/pgrep", "-x", "-u", str(os.getuid()), "(carry-desktop|activity)"],
        stdout=subprocess.DEVNULL,
    )
    if result.returncode == 0:
        sys.exit("Carry is already running. Quit the previous session before starting another.")
    if result.returncode != 1:
        sys.exit("Could not check for another Carry session.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="prepare the desk and print the command without launching")
    args = parser.parse_args()
    if not args.dry_run:
        check_desktop()

    session = Path(tempfile.mkdtemp(prefix="carry-demo-")).resolve()
    desk = session / "Desk"
    generate.write(desk, seed=7)
    shutil.copytree(ROOT / "e2e/fixtures/inventory-recount", session / "Inventory")
    env = os.environ.copy()
    model = bool(env.get("OPENAI_API_KEY", "").strip())
    env.update(
        CARRY_FILE_ROOT=str(desk),
        CARRY_OPERATE_FOLDER=str(desk),
        CARRY_MEMORY=str(session / "memory.json"),
        CARRY_TALK_MODEL="1" if model else "0",
    )
    env.setdefault("CARRY_CHAT_SCREEN", "0")
    command = ["cargo", "run", "--locked", "-p", "carry-desktop", "--", "--shell", "--live", CONFIG]
    if model:
        command.append("--activity")
        print("Model enabled. Foreground text and examples can be shared. Use fictional data.")
    else:
        print("Local workflows and command chat. Export OPENAI_API_KEY to enable autocomplete and AI chat.")
    print("In Finder press Shift-Command-G and enter this folder")
    print(desk, flush=True)
    if args.dry_run:
        print(" ".join(command))
        return
    os.chdir(ROOT)
    try:
        os.execvpe(command[0], command, env)
    except FileNotFoundError:
        sys.exit("Install Rust with rustup and make cargo available on PATH.")


if __name__ == "__main__":
    main()
