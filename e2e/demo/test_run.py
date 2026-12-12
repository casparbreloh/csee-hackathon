"""Offline demo checks. The live path stops at a simulated process handoff."""
import os
import subprocess
import sys
import tempfile
import unittest
from contextlib import ExitStack
from pathlib import Path
from unittest.mock import patch

import run

invoke = subprocess.run

DEMO = Path(__file__).resolve().parent
SHELL = ["--shell", "--live", "e2e/demo/live/combined.json"]
COMMAND = ["cargo", "run", "--locked", "-p", "carry-desktop", "--", *SHELL]


class Launch(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        self.folder = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        stack.enter_context(patch.object(tempfile, "tempdir", str(self.folder)))
        stack.enter_context(patch.dict(os.environ, {"CARRY_MEMORY": "/unused"}, clear=True))
        stack.enter_context(patch.object(sys, "platform", "darwin"))
        stack.enter_context(patch.object(sys, "argv", ["run.py"]))
        stack.enter_context(patch("os.chdir"))
        self.launch = stack.enter_context(patch("os.execvpe"))
        self.pgrep = stack.enter_context(patch("subprocess.run", return_value=subprocess.CompletedProcess([], 1)))

    def test_from_another_directory_no_key_no_cargo(self):
        def prepare():
            output = invoke(
                [sys.executable, "-B", str(DEMO / "run.py"), "--dry-run"],
                cwd=self.folder, env={"TMPDIR": str(self.folder), "PATH": str(self.folder)},
                text=True, timeout=10, capture_output=True, check=True,
            ).stdout
            self.assertIn(" ".join(COMMAND), output)
            self.assertNotIn("--activity", output)

        prepare()
        desk, = self.folder.glob("*/Desk")
        for name in ("Purchase requests.csv", "open.tsv"):
            self.assertEqual((desk / name).read_bytes(), (DEMO / "sample" / name).read_bytes())
        self.assertTrue((desk.parent / "Inventory/Inventory recount.csv").is_file())
        source = desk / "Intake/P-241.txt"
        filed = desk / "Vendor review/P-241.txt"
        source.rename(filed)
        prepare()
        self.assertFalse(source.exists())
        self.assertTrue(filed.exists())
        self.assertEqual(len(list(self.folder.glob("*/Desk/Intake/P-241.txt"))), 1)

    def test_combined_mode_uses_an_isolated_root_and_keeps_keys_off_the_command_line(self):
        os.environ["OPENAI_API_KEY"] = "synthetic-token"
        with patch("builtins.print") as output:
            run.main()
        self.assertNotIn("synthetic-token", str(output.call_args_list))
        self.launch.assert_called_once()
        binary, command, env = self.launch.call_args.args
        self.assertEqual(binary, "cargo")
        self.assertEqual(command, [*COMMAND, "--activity"])
        desk = Path(env["CARRY_FILE_ROOT"])
        self.assertEqual(desk.parent.parent, self.folder)
        self.assertEqual(Path(env["CARRY_MEMORY"]), desk.parent / "memory.json")
        self.assertEqual(Path(env["CARRY_OPERATE_FOLDER"]), desk)
        self.assertEqual(env["CARRY_CHAT_SCREEN"], "0")
        self.assertEqual(env["CARRY_TALK_MODEL"], "1")

    def test_no_exported_key_runs_workflows_without_cloud_chat(self):
        os.environ["CARRY_TALK_MODEL"] = "1"
        with patch("builtins.print"):
            run.main()
        _, command, env = self.launch.call_args.args
        self.assertEqual(command, COMMAND)
        self.assertEqual(env["CARRY_TALK_MODEL"], "0")

    def test_existing_watcher_stops_launch_before_creating_a_desk(self):
        self.pgrep.return_value = subprocess.CompletedProcess([], 0)
        with self.assertRaisesRegex(SystemExit, "already running"):
            run.main()
        self.launch.assert_not_called()
        self.assertEqual(list(self.folder.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
