"""Run carry-desktop against an isolated Agent Browser and a fictional loopback model."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import tempfile
import threading
import time
import uuid


BINARY = Path(os.environ.get(
    "CARRY_DESKTOP_BINARY", Path(__file__).resolve().parents[1] / "target/debug/carry-desktop"
)).resolve(strict=True)
PAGE = b"""<!doctype html><meta charset="utf-8"><title>Print proofs</title>
<style>input,textarea{width:480px;font:18px/24px system-ui;padding:8px;display:block}</style>
<form onsubmit="window.submits++;return false">
<input id="reply" aria-label="Reply">
<textarea id="notes" aria-label="Notes"></textarea>
<input id="secret" type="password"><button>Send</button></form>
<p>Unrelated confidential paragraph</p>
<script>window.submits=0;window.edits=0;reply.oninput=()=>edits++</script>"""


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(PAGE)

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        data = json.loads(payload["input"][0]["content"][0]["text"])
        self.server.requests.append(data)
        if data["prefix"] == "Can you please":
            self.server.waiting.set()
            self.server.release.wait(3)
        suffix = {
            "Can you please": " reply.",
            "Thank you for": " your help.",
            "Have a nice": " day.",
            "Please let me": " know.",
        }.get(data["prefix"], "")
        message = {"type": "output_text", "annotations": [], "text": json.dumps({"suffix": suffix})}
        response = json.dumps({
            "id": "resp_test", "model": "gpt-6-luna", "status": "completed",
            "output": [{"type": "message", "id": "msg_test", "role": "assistant",
                        "status": "completed", "content": [message]}],
        }).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)

    def log_message(self, *_):
        pass


def exercise(home, server):
    url = f"http://127.0.0.1:{server.server_port}"
    program = shutil.which("agent-browser")
    assert program, "Put agent-browser on PATH"
    session = f"inline-{uuid.uuid4().hex[:12]}"
    chromium = Path(os.environ["AGENT_BROWSER_EXECUTABLE_PATH"]).resolve(strict=True)
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "TMPDIR": home, "AGENT_BROWSER_SOCKET_DIR": home,
        "AGENT_BROWSER_EXECUTABLE_PATH": str(chromium), "AGENT_BROWSER_NO_VERSION_CHECK": "1",
        "AGENT_BROWSER_ARGS": "--disable-background-networking,--disable-component-update,"
                              "--disable-sync,--no-first-run,--proxy-server=http://127.0.0.1:9",
    }

    def run(*args, script=None):
        output = subprocess.run(
            [program, "--json", "--session", session, *args], input=script, text=True,
            env=env, cwd=home, stdout=subprocess.PIPE, timeout=10,
        )
        result = json.loads(output.stdout)
        assert result["success"], result.get("error")
        return result["data"]

    def evaluate(script):
        response = run("eval", "--stdin", script=script)
        assert response["lifecycle"]["reused"]
        return response.get("result")

    def read(expected):
        assert select.select([child.stdout], [], [], 6)[0], f"Timeout waiting for {expected}"
        line = child.stdout.readline().strip()
        assert line.startswith(expected), line or child.stderr.read(512)

    def suggest(prefix, field="reply"):
        evaluate(f'{field}.value="";{field}.focus()')
        run("keyboard", "type", prefix)
        read("Completion shown")
        assert evaluate(f"{field}.value") == prefix

    child = None
    try:
        run("open", url)
        child = subprocess.Popen(
            [BINARY, "--activity", "--browser", session],
            env={**env, "OPENAI_BASE_URL": url + "/v1", "OPENAI_API_KEY": "fictional",
                 "CARRY_MODEL": "gpt-6-luna"},
            cwd=home, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
        read("Browser activity ready")
        run("type", "#reply", "Can you please")
        assert server.waiting.wait(5)
        evaluate('reply.value="Manual edit";notes.focus()')
        server.release.set()
        assert not select.select([child.stdout], [], [], 0.4)[0]
        assert evaluate("[reply.value,notes.value]") == ["Manual edit", ""]
        print("PASS  a prediction returned after focus moved cannot appear")

        suggest("Thank you for")
        evaluate('reply.dispatchEvent(new KeyboardEvent("keydown",{key:"Tab",bubbles:true}));window.edits=0')
        assert evaluate("reply.value") == "Thank you for"
        run("press", "Tab")
        read("Completion verified")
        assert evaluate("[reply.value,edits,submits]") == ["Thank you for your help.", 1, 0]
        run("press", "Tab")
        assert evaluate("document.activeElement.id") == "notes"
        print("PASS  exact suffix, one trusted acceptance, readback and normal second Tab")

        suggest("Have a nice")
        run("press", "Escape")
        read("Completion dismissed")
        assert evaluate("[reply.value,submits]") == ["Have a nice", 0]
        run("type", "#secret", "Fictional details")
        time.sleep(0.45)
        suggest("Please let me")
        evaluate("notes.focus()")
        run("press", "Tab")
        assert evaluate("[reply.value,notes.value,submits]") == ["Please let me", "", 0]
        suggest("Have a nice", "notes")
        samples = server.requests
        assert [(d["label"], d["accepted"], d["dismissed"]) for d in samples] == [
            ("Reply", 0, 0), ("Reply", 0, 0), ("Reply", 1, 0), ("Reply", 1, 1), ("Notes", 0, 0),
        ], samples
        assert all(not d["examples"] and not d["context"] for d in samples)
        assert "confidential" not in json.dumps(samples)
        print("PASS  dismissal, private field, stale focus and scoped outcome feedback")

        child.send_signal(signal.SIGINT)
        assert child.wait(timeout=6) == 0, child.stderr.read(512)
        assert evaluate("window[Symbol.for('carry.activity.inline.v1')] === undefined")
        run("press", "Tab")
        assert evaluate("[notes.value,submits]") == ["Have a nice", 0]
        print("PASS  Ctrl+C removes the hint and leaves the existing session open")
    finally:
        if child and child.poll() is None:
            child.kill()
            child.wait(timeout=4)
        run("close")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ci-", dir="/tmp") as home, \
            ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.requests = []
        server.waiting = threading.Event()
        server.release = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(home, server)
        finally:
            server.shutdown()
