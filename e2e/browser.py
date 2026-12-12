"""Run the shipped page adapter through Agent Browser in a disposable local tab."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import uuid

SCRIPT = (Path(__file__).resolve().parents[1] / "crates/desktop/src/browser.js").read_text()
PAGE = b"""<!doctype html><meta charset="utf-8"><title>Print proofs</title>
<form onsubmit="window.submits++;return false">
<label>Reply<textarea id="reply" oninput="window.inputs++"></textarea></label>
<input aria-label="Subject">
<input aria-label="Secret" type="password">
<input aria-label="Code" autocomplete="one-time-code">
<input aria-label="Hidden" hidden>
<input aria-label="Masked" style="-webkit-text-security:disc">
<input aria-label="Reviewed" readonly>
<input aria-label="Set" value="Already filled">
<input aria-label="Address">
<input aria-label="address:">
<button>Send</button></form>
<script>window.submits=0;window.inputs=0</script>"""


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(PAGE)

    def log_message(self, *_):
        pass


def exercise(home, url):
    program = shutil.which("agent-browser")
    assert program, "Put agent-browser on PATH"
    session = f"carry-test-{uuid.uuid4().hex[:12]}"
    chromium = Path(os.environ["AGENT_BROWSER_EXECUTABLE_PATH"]).resolve(strict=True)
    env = {
        "PATH": os.environ["PATH"],
        "HOME": home, "TMPDIR": home, "AGENT_BROWSER_SOCKET_DIR": home,
        "AGENT_BROWSER_EXECUTABLE_PATH": str(chromium),
        "AGENT_BROWSER_ARGS": "--disable-background-networking,--disable-component-update,"
                              "--disable-sync,--no-first-run,--proxy-server=http://127.0.0.1:9",
    }

    def run(*args, script=None):
        output = subprocess.run(
            [program, "--json", "--session", session, *args], input=script, text=True,
            env=env, cwd=home, stdout=subprocess.PIPE, timeout=15,
        )
        result = json.loads(output.stdout)
        assert result["success"], result.get("error")
        return result["data"]

    def evaluate(script):
        response = run("eval", "--stdin", script=script)
        assert response["lifecycle"]["reused"]
        return response.get("result")

    def page(action, **kw):
        request = json.dumps(dict(action=action, **kw))
        return evaluate(f"{SCRIPT}({request})")

    def select():
        fields = page("list")
        assert [f["label"] for f in fields] == ["Reply", "Subject"], fields
        assert all(set(f) == {"label", "title", "key", "origin"} for f in fields)
        return fields[0]["key"]

    try:
        run("open", url)
        assert session in run("session", "list")["sessions"]
        key = select()
        assert page("read", key=key) == ""
        assert evaluate("[reply.value, inputs, submits]") == ["", 0, 0]
        text = 'Thanks, Jo! "Proofs"\n${line} / </script> — café'
        assert page("write", key=key, text=text) is True
        assert page("read", key=key) == text
        assert evaluate("[reply.value, inputs, submits]") == [text, 1, 0]
        evaluate('reply.value = ""')
        assert page("write", key=key, text=text) is False
        print("PASS  visible empty fields only, literal text, readback, once, no submission")
        for alteration in [
            'reply.value="manual edit"', 'reply.disabled=true', 'reply.readOnly=true',
            'reply.hidden=true', 'reply.setAttribute("aria-label","Different")',
            'reply.replaceWith(reply.cloneNode(true))', 'document.title="Other ticket"',
            'history.pushState(null, "", "/other")', 'reply.maxLength=1',
            'reply.form.append(reply.cloneNode(true))',
        ]:
            run("open", url)
            key = select()
            evaluate(alteration)
            assert not page("write", key=key, text=text), alteration
            assert evaluate("[inputs, submits]") == [0, 0]
            print("PASS ", alteration)
        run("open", url)
        key = select()
        run("open", url)
        assert not page("write", key=key, text=text)
        assert evaluate("[reply.value, inputs, submits]") == ["", 0, 0]
        print("PASS  same URL in a new document")
    finally:
        run("close")


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory(dir="/tmp") as home:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(home, f"http://127.0.0.1:{server.server_port}/ticket")
        finally:
            server.shutdown()
