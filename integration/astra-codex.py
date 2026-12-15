"""Feed a synthetic catalog from the Astra CPR fixture to a local Codex app-server.
Only initialize + model/list are sent. No user configuration or real API key is needed.
"""
import argparse
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from contextlib import contextmanager
import urllib.parse

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("codex", type=Path, help="Installed codex executable")
parser.add_argument("--padding", type=int, default=160000)
args = parser.parse_args()
catalog = Path(__file__).resolve().parents[1] / f".runtime/integration/astra-catalog-{args.padding}.json"
body = catalog.read_bytes()
models = json.loads(body)["models"]
alias = "gpt-6.3-astra-free"
assert len(models) == 5 and all(m["description"] == "Local fixture" for m in models)
assert any(m["slug"] == alias for m in models)
requests = []


class Catalog(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        uri = urllib.parse.urlsplit(self.path)
        requests.append(uri.path)
        if uri.path != "/v1/models":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


@contextmanager
def isolated_home():
    tmp = tempfile.TemporaryDirectory(prefix="astra-model-list-")
    try:
        yield tmp.name
    finally:
        # Windows may retain a short-lived handle after app-server has exited.
        for attempt in range(50):
            try:
                tmp.cleanup()
                break
            except PermissionError as error:
                if getattr(error, "winerror", None) != 32 or attempt == 49:
                    raise
                time.sleep(.1)


with isolated_home() as tmp, \
        http.server.ThreadingHTTPServer(("127.0.0.1", 0), Catalog) as httpd:
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{httpd.server_port}/v1"
    home = Path(tmp)
    (home / "config.toml").write_text(f"""
model_provider = "fixture"
model = "gpt-6.3-astra"
check_for_update_on_startup = false
[model_providers.fixture]
name = "OpenAI"
base_url = "{url}"
model_catalog_url = "{url}/models"
wire_api = "responses"
requires_openai_auth = true
experimental_bearer_token = "local-fixture"
[features]
api_key_model_discovery = true
""", encoding="utf8")
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("CODEX_", "OPENAI_"))}
    env.update(CODEX_HOME=tmp, NO_PROXY="127.0.0.1,localhost",
               HTTPS_PROXY="http://127.0.0.1:1", HTTP_PROXY="http://127.0.0.1:1")
    with subprocess.Popen([str(args.codex.resolve()), "app-server", "--listen", "stdio://"],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          cwd=home.parent, env=env, text=True, encoding="utf8") as proc:
        def send(msg):
            proc.stdin.write(json.dumps(msg)+"\n")
            proc.stdin.flush()

        def reply(number):
            for line in proc.stdout:
                msg = json.loads(line)
                if msg.get("id") == number:
                    assert "result" in msg, msg.get("error")
                    return msg["result"]
            raise RuntimeError("app-server did not respond")

        timer = threading.Timer(35, proc.kill)
        timer.start()
        try:
            send({"id":1, "method":"initialize", "params":{"clientInfo":{
                "name":"local_catalog_check","version":"1.0.0","title":"Local catalog check"}}})
            reply(1)
            send({"method":"initialized"})
            send({"id":2, "method":"model/list", "params":{"includeHidden":False}})
            visible = reply(2)["data"]
            print("Catalog bytes",len(body),"local GETs",requests,"model IDs",[m["id"] for m in visible])
            assert "/v1/models" in requests
            selected = [m for m in visible if m["id"] == alias]
            assert len(selected) == 1 and selected[0]["displayName"] == "GPT-6.3 Astra · 公益", selected
            assert any(m["id"] == "gpt-6.3-astra" for m in visible)
            print("PASS model/list visible alias, name and original model")
        finally:
            timer.cancel()
            proc.stdin.close()
            try:
                proc.wait(timeout=4)
            except subprocess.TimeoutExpired:
                proc.kill()
            httpd.shutdown()
