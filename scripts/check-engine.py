"""Smoke-test the bundled local JSONL server without credentials or network."""
import json
import os
import selectors
import subprocess
import sys
import tempfile
import time

with tempfile.TemporaryDirectory() as home:
    env = dict(os.environ, HOME=home, CODEX_HOME=home)
    with subprocess.Popen(
        [sys.argv[1], "app-server", "--listen", "stdio://"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, env=env
    ) as p:
        try:
            request = {"id": 1, "method": "initialize", "params": {
                "clientInfo": {"name": "codespace", "title": "CodeSpace", "version": "0.6.0"}
            }}
            p.stdin.write(json.dumps(request).encode() + b"\n")
            p.stdin.flush()
            with selectors.DefaultSelector() as sel:
                sel.register(p.stdout, selectors.EVENT_READ)
                end = time.monotonic() + 25
                buf = b""
                while time.monotonic() < end:
                    if not sel.select(max(0, end - time.monotonic())):
                        break
                    chunk = os.read(p.stdout.fileno(), 65536)
                    if not chunk:
                        break
                    buf += chunk
                    while b"\n" in buf:
                        line, buf = buf.split(b"\n", 1)
                        try:
                            reply = json.loads(line)
                        except ValueError:
                            continue
                        if reply.get("id") == 1:
                            assert "result" in reply and "error" not in reply, reply
                            print("Bundled Codex App Server initialize: OK")
                            sys.exit(0)
                raise RuntimeError("No successful initialize response")
        finally:
            p.kill()
            p.wait()
