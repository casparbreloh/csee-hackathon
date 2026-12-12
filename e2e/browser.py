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

import select
import time

BINARY = Path(__file__).resolve().parents[1] / "target/debug/examples/browser-check"
PAGE = b"""<!doctype html><meta charset="utf-8"><title>Print proofs</title>
<dl><dt>Job</dt><dd id="job">P-01</dd><dt>Kind</dt><dd id="kind">Proof</dd></dl>
<form onsubmit="window.submits++;return false">
<label>Reply<textarea id="reply" oninput="window.inputs++"></textarea></label>
<input aria-label="Subject">
<input aria-label="Secret" type="password">
<input aria-label="API key">
<input aria-label="Confirm" name="otp">
<input aria-label="Alternate" placeholder="Enter your passphrase">
<input aria-label="Code from email" id="verification_code">
<input aria-label="Details" name="card-number">
<input aria-label="Account" title="CVC">
<label>Security code<input aria-label="Code here"></label>
<input aria-label="Sign in" id="accessPin">
<input aria-label="Private" readonly placeholder="Enter API key" value="Fictional">
<span id="hint" hidden>Enter your one-time password</span>
<span id="api">API key</span><span id="security">Security code</span>
<input aria-label="Inbox code" aria-describedby="hint">
<input aria-label="Notes" aria-describedby="hint api" readonly value="Fictional">
<input aria-label="Digits" aria-labelledby="security">
<input aria-label="Code A" id="PINCode">
<input aria-label="Code B" name="OTPInput">
<input aria-label="Code C" id="cardcvv">
<input aria-label="Code D" id="userpin">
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
    holding_score = threading.Event()
    release_score = threading.Event()
    resumed = threading.Event()
    traces = set()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/api/public/otel/v1/traces":
            spans = body["resourceSpans"][0]["scopeSpans"][0]["spans"]
            self.traces.add(spans[0]["traceId"])
            if self.release_score.is_set():
                self.resumed.set()
        elif self.path == "/api/public/scores":
            assert all(score["traceId"] in self.traces for score in body)
            scores = {score["name"]: score["value"] for score in body}
            if scores.get("accepted") == 0:
                self.holding_score.set()
                self.release_score.wait(5)
        else:
            return self.send_error(404)
        self.send_response(202)
        self.end_headers()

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
    session = f"carry-e2e-{uuid.uuid4().hex[:12]}"
    chromium = Path(os.environ["AGENT_BROWSER_EXECUTABLE_PATH"]).resolve(strict=True)
    env = {
        "PATH": os.environ["PATH"],
        "HOME": home, "TMPDIR": home, "AGENT_BROWSER_SOCKET_DIR": home,
        "AGENT_BROWSER_EXECUTABLE_PATH": str(chromium),
        "AGENT_BROWSER_NO_VERSION_CHECK": "1",
        "AGENT_BROWSER_ARGS": "--disable-background-networking,--disable-component-update,"
                              "--disable-sync,--no-first-run,--proxy-server=http://127.0.0.1:9",
    }

    def run(*args, script=None, name=session):
        output = subprocess.run(
            [program, "--json", "--session", name, *args], input=script, text=True,
            env=env, cwd=home, stdout=subprocess.PIPE, timeout=15,
        )
        result = json.loads(output.stdout)
        assert result["success"], result.get("error")
        return result["data"]

    def evaluate(script):
        response = run("eval", "--stdin", script=script)
        assert response["lifecycle"]["reused"]
        return response.get("result")


    child = live = None

    def send(command):
        print(command, file=child.stdin, flush=True)
        assert select.select([child.stdout], [], [], 8)[0], "Actor timed out"
        line = child.stdout.readline().strip()
        assert line, "Actor exited"
        return line if line in ("quiet", "pending") else json.loads(line)

    def settle():
        assert send("watch") == "pending"
        time.sleep(0.35)
        return send("watch")

    def fresh(number, kind="Proof"):
        run("open", url)
        evaluate(f'job.textContent="P-{number}";kind.textContent="{kind}";reply.focus()')
        return settle()

    text = 'Thanks, Jo! "Proofs"\n$' + '{line} / </script> — café'
    expected = {"runs": 2, "changes": [{"field": "Reply", "value": text}]}
    try:
        run("open", url)
        child = subprocess.Popen([BINARY, session], cwd=home, env=env, text=True,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        snapshot = send("read")
        assert snapshot["fields"] == {"Reply": "", "Subject": ""} and snapshot["facts"] == {"Kind": "Proof"}, (
            list(snapshot["fields"]), list(snapshot["facts"]))
        print("PASS  sensitive fields and read-only values are excluded")
        for row in [1, 2]:
            assert fresh(row) == "quiet"
            run("fill", "#reply", text)
            run("focus", "[aria-label=Subject]")
            assert settle() == "pending"
        print("PASS  two manual examples without a request or teaching controls")
        assert fresh(3, "Delivery") == "quiet"
        assert fresh(4) == expected
        assert send("escape")["outcome"] == "dismissed"
        assert evaluate("[reply.value, inputs, submits]") == ["", 0, 0]
        assert send("watch") == "pending"
        print("PASS  unrelated work, Escape and repeated focus stay quiet")
        assert fresh(5) == expected
        trace = send("tab")
        assert trace["scores"]["verified_completion"] == 1, trace
        assert trace["model"] is None and trace["write"]["calls"] == 1
        assert evaluate("[reply.value, inputs, submits]") == [text, 1, 0]
        print("PASS  automatic review, literal text, readback, once, no submission")
        for index, alteration in enumerate([
            'reply.value="manual edit"', 'reply.disabled=true', 'reply.readOnly=true',
            'reply.hidden=true', 'reply.setAttribute("aria-label","Different")',
            'reply.replaceWith(reply.cloneNode(true))', 'document.title="Other ticket"',
            'history.pushState(null, "", "/other")', 'reply.maxLength=1',
            'reply.form.append(reply.cloneNode(true))',

            'job.textContent="P-100"', 'kind.textContent="Other"', 'location.reload()',
        ], start=6):
            assert fresh(index) == expected
            evaluate(alteration)
            trace = send("tab")
            assert trace["scores"]["verified_completion"] == 0, (alteration, trace)
            assert evaluate("[inputs, submits]") == [0, 0]
            print("PASS ", alteration)

        def wait_until(js, expected):
            until = time.monotonic() + 4
            while time.monotonic() < until:
                if evaluate(js) == expected:
                    return
                time.sleep(.06)
            raise AssertionError((js, expected))

        run("open", url)
        listener = session+"-carry"
        run("connect",run("get","cdp-url")["cdpUrl"],name=listener)
        live = subprocess.Popen([BINARY.parents[1] / "carry", "--browser", listener, "--trace", "--memory", "examples", "--langfuse"],
                                cwd=home, env=dict(env, LANGFUSE_BASE_URL=url.removesuffix("/ticket"), LANGFUSE_PUBLIC_KEY="demo",
                                                   LANGFUSE_SECRET_KEY="fixture"), stdout=subprocess.PIPE, text=True)
        for job in ("L-1", "L-2"):
            evaluate(f'job.textContent="{job}";reply.value="";reply.focus()')
            assert select.select([live.stdout],[],[],10)[0]
            assert json.loads(live.stdout.readline())["decision"]=="wait"
            if job=="L-1":
                evaluate("""window.checks=0;
                  const visible=reply.checkVisibility.bind(reply)
                  reply.checkVisibility=(...args)=>{window.checks++;return visible(...args)};true""")
                time.sleep(1.05)
                checks = evaluate("window.checks")
                assert checks <= 2, f"{checks} redundant field inspections while idle"
                print("PASS  idle page waits for a signal")
            run("fill", "#reply", "Review")
            run("focus", "[aria-label=Subject]")
            time.sleep(.9)
        evaluate('job.textContent="L-3";reply.value="";window.inputs=0;reply.focus()')
        hint = "Boolean(document.querySelector('[data-carry-hint]'))"
        wait_until(hint, True)
        assert evaluate("[reply.value, inputs, submits]") == ["", 0, 0]
        run("press", "Tab")
        wait_until("reply.value", "Review")
        wait_until(hint, False)
        assert evaluate("[inputs, submits]") == [1, 0]
        assert select.select([live.stdout], [], [], 4)[0]
        result = json.loads(live.stdout.readline())
        assert result["outcome"] == "verified" and result["write"]["calls"] == 1
        print("PASS  real app observed two edits, rendered an inline hint and handled Tab")

        evaluate("""window.addEventListener("keydown", () => reply.style.transform = "translateY(8px)",
                    {capture:true, once:true});
            job.textContent="L-3b";reply.value="";window.inputs=0;reply.focus()""")
        wait_until(hint, True)
        run("press", "Tab")
        wait_until(hint, False)
        observed = evaluate("[document.activeElement.ariaLabel, reply.value, inputs, submits]")
        assert observed == ["Subject", "", 0, 0], observed
        assert select.select([live.stdout], [], [], 4)[0]
        assert json.loads(live.stdout.readline())["write"]["calls"] == 0
        print("PASS  a field moving during keydown leaves Tab to the browser")

        for number, action in [(4, "Escape"), (5, "T")]:
            evaluate(f'job.textContent="L-{number}";reply.value="";window.inputs=0;reply.focus()')
            wait_until(hint, True)
            run("press", action)
            wait_until(hint, False)
            assert select.select([live.stdout], [], [], 4)[0]
            result = json.loads(live.stdout.readline())
            assert result["write"]["calls"] == 0
            assert result["outcome"] == ("dismissed" if number == 4 else "superseded")
            assert evaluate("reply.value").lower() == ("" if number == 4 else "t")
            if number == 4:
                assert Fixture.holding_score.wait(3)
        print("PASS  Escape and typing clear the inline value without accepting")
        run("focus", "[aria-label=Subject]")
        evaluate('job.textContent="L-6";reply.value="";reply.focus()')
        assert select.select([live.stdout], [], [], 3)[0]
        assert json.loads(live.stdout.readline())["outcome"] == "quiet"
        correction = json.loads((Path(home) / "examples").read_text())[-1]
        assert correction["item"] == "L-5"
        assert correction["changes"][0]["value"].lower() == "t"
        Fixture.release_score.set()
        assert Fixture.resumed.wait(3)
        print("PASS  a manual correction survives a pending score and export resumes")

        evaluate("""document.body.innerHTML='<table><thead><tr><th>Ticket<th>Kind<th>Queue</thead><tbody>'+
        ['F-1','F-2','F-3','F-4'].map(id=>'<tr><td>'+id+'<td>Loan<td><input id="'+id+'">').join('')+'</tbody></table>'""")
        for row in ("F-1","F-2"):
            run("focus","#"+row)
            assert select.select([live.stdout], [], [], 4)[0]
            assert json.loads(live.stdout.readline())["decision"] == "wait"
            run("fill","#"+row,"Registrar")
            time.sleep(.8)
        run("focus","#F-3")
        wait_until(hint, True)
        evaluate("document.getElementById('F-3').closest('tr').cells[1].textContent='Return'")
        wait_until(hint, False)
        assert evaluate("document.getElementById('F-3').value") == ""
        print("PASS  changed facts retire the marker before the user presses Tab")
        run("focus","#F-4")
        wait_until(hint, True)
        run("press","Tab")
        wait_until("document.getElementById('F-4').value", "Registrar")
        assert evaluate("document.getElementById('F-3').value") == ""
        print("PASS  focused row changes, other rows with matching labels are untouched")

        evaluate("""document.body.innerHTML='<dl><dt>Pass</dt><dd id="number">P-01</dd><dt>Kind</dt><dd>Speaker</dd></dl>'+
            '<form><input id="zone" aria-label="Zone"><input id="badge" aria-label="Badge"><button type="button" id="next">Next</button></form>';
            window.written=[]; addEventListener("input", e=>written.push(e.target.id));
            window.openPass=n=>{number.textContent="P-"+n; zone.value=badge.value=""; written=[]; zone.focus()}; openPass(1)""")
        for n in [1, 2]:
            if n == 2:
                evaluate("openPass(2)")
            time.sleep(.45)
            run("fill", "#zone", "East")
            run("fill", "#badge", "Guest")
            run("focus", "#next")
            time.sleep(.65)

        evaluate("openPass(3)")
        wait_until(hint, True)
        assert evaluate("[zone.value,badge.value,written]") == ["", "", []]
        run("press", "Escape")
        wait_until(hint, False)
        assert evaluate("[zone.value,badge.value,written]") == ["", "", []]
        print("PASS  one Escape dismisses both values without an edit")

        evaluate("openPass(4)")
        wait_until(hint, True)
        run("press", "Tab")
        wait_until("written.length", 2)
        assert evaluate("[zone.value,badge.value,written]") == ["East", "Guest", ["zone", "badge"]]
        assert evaluate("[document.activeElement.id,zone.selectionStart,zone.selectionEnd]") == ["zone", 4, 4]
        run("press", "Tab")
        assert evaluate("[document.activeElement.id,written]") == ["badge", ["zone", "badge"]]
        print("PASS  one Tab fills both fields, the next moves focus normally")
    finally:
        Fixture.release_score.set()
        if live:
            live.terminate()
            live.wait(timeout=4)
            run("close",name=listener)
        if child:
            child.stdin.close()
            child.wait(timeout=5)
        run("close")

if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory(dir="/tmp") as home:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(home, f"http://127.0.0.1:{server.server_port}/ticket")
        finally:
            server.shutdown()
