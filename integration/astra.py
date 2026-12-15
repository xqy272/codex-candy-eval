"""Only for run_host.py --astra-fixture. No production URL or existing secrets."""
from concurrent.futures import ThreadPoolExecutor
import json
import time
import urllib.error
import urllib.request

from native_client import Client, ROOT, WORK

c = Client()
assert c.control.get("astra_fixture") and not c.api("/api/admin/accounts")["items"]
for package in ["candy-eval-1.4.8", "pool-insights-1.4.13"]:
    c.install(ROOT / f"dist/cloudops.codex-{package}-x86_64-unknown-linux-gnu.tar.gz")
archive = ROOT / "dist/cloudops.codex-astra-router-1.4.14-x86_64-unknown-linux-gnu.tar.gz"
installed, digest = c.install(archive)
instances = "/api/admin/plugins/instances"
item = next(i for i in c.api(instances) if i["artifactSha256"] == digest)
assert not item["running"]
print("Installed. Binding stages:", [b["stage"] for b in item["bindings"]], flush=True)
real = "gpt-6.3-astra"
alias = real + "-free"
label = "GPT-6.3 Astra · 公益"
for letter in "AB":
    c.api("/api/admin/accounts/import", {"provider": "openai", "data": {
        "authentication_kind": "api_key", "name": "Fixture " + letter,
        "base_url": "http://127.0.0.1:18381/v1", "api_key": "fixture-upstream-" + letter.lower(),
        "transport": "http"}})
accounts = c.api("/api/admin/accounts")["items"]
assert len(accounts) == 2
public = next(a for a in accounts if a["name"] == "Fixture B")
account = public["id"]


def toggle(enabled):
    c.api("/api/admin/accounts/update", {"accountId": account, "enabled": enabled,
          "concurrencyLimit": None, "weight": 1, "groupIds": [],
          "modelAccess": {"mode": "allowlist", "models": [real]}})


toggle(True)
def client(name):
    return c.api("/api/admin/client-keys/create", {"name": name, "groupIds": [],
                 "maxConcurrency": 8, "requestsPerMinute": 0})


owner, guest = client("owner"), client("guest")
configuration = {"alias": alias, "displayName": label, "upstreamModel": real,
                 "accountIds": [account], "clientKeyIds": [owner["id"]]}
c.api(instances + "/update", {"id": item["id"], "instance": {
    **{k: item[k] for k in ("name", "artifactSha256", "bindings")},
    "configuration": configuration, "enabled": True, "expectedRevision": item["revision"]}})
running = next(i for i in c.api(instances) if i["id"] == item["id"])
assert running["running"], running.get("loadError")
assert sum(i["running"] for i in c.api(instances)) == 3


def request(model=None, key=owner, stream=False, catalog="/v1/models?client_version=0.171.0"):
    path = "/v1/responses" if model else catalog
    payload = json.dumps({"input": [{"role": "user", "content": "fixture"}],
                          "instructions": "B" if model == alias else "AA",
                          "model": model, "store": False, "stream": stream}).encode() if model else None
    req = urllib.request.Request(c.base + path, data=payload, headers={
        "Content-Type": "application/json", "Authorization": "Bearer " + key["plaintextKey"]})
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(req, timeout=30) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def ledger():
    time.sleep(1.2)
    return [(row["account"], row["model"]) for row in
            json.loads((WORK / "upstream-observations.json").read_text())["timeline"]]


for _ in range(25):
    status, body = request()
    if status == 200 and alias.encode() in body:
        break
    time.sleep(0.4)
assert status == 200 and alias.encode() in body, (status, body[:180])
models = {m["slug"]: m for m in json.loads(body)["models"]}
assert models[alias]["display_name"] == label and models[real]["display_name"] != label
assert alias.encode() in request(catalog="/v1/models")[1]
for path in ["/v1/models", "/v1/models?client_version=0.171.0"]:
    status, body = request(key=guest, catalog=path)
    assert status == 200 and alias.encode() not in body
assert request(alias, guest)[0] >= 400 and not ledger()
print("PASS Codex display name, ordinary catalog, unauthorized key", flush=True)
for model, acct, stream in [(real, "A", False), (alias, "B", True), ("gpt-6.2-sol", "A", False)]:
    status, body = request(model, stream=stream)
    assert status == 200 and b"21" in body, (model, status, body[:200])
    if stream:
        assert b"response.completed" in body
    assert ledger()[-1] == (acct, real if model == alias else model), ledger()
    print("PASS", model, "->", acct, flush=True)
with ThreadPoolExecutor(4) as executor:
    assert all(code == 200 for code, _ in executor.map(request, [real, alias] * 2))
rows = ledger()
assert len(rows) == 7 and rows.count(("A", real)) == rows.count(("B", real)) == 3, rows
facts = json.loads((WORK / "upstream-observations.json").read_text())["request_facts"]
assert [f["instructions_chars"] for f in facts] == [1 if a == "B" else 2 for a, _ in rows]
toggle(False)
assert request(alias)[0] >= 400 and ledger() == rows
toggle(True)
marker = WORK / "astra-reject"
try:
    marker.touch()
    assert request(alias)[0] >= 400
    assert ledger() == rows + [("B", real)], ledger()
finally:
    marker.unlink(missing_ok=True)
assert request(real)[0] == 200
assert ledger() == rows + [("B", real), ("A", real)]
print("PASS mixed concurrency, disabled pool, upstream 403, no crossover, normal still works")
alias = "astra-community"
configuration.update(alias=alias, displayName="自选公益线路")
c.api(instances + "/update", {"id": running["id"], "instance": {
    **{k: running[k] for k in ("name", "artifactSha256", "bindings")},
    "configuration": configuration, "enabled": True, "expectedRevision": running["revision"]}})
status, body = request()
assert status == 200 and b"gpt-6.3-astra-free" not in body
assert any(m["slug"] == alias and m["display_name"] == "自选公益线路" for m in json.loads(body)["models"])
assert request(alias, guest)[0] >= 400
assert ledger() == rows + [("B", real), ("A", real)]
print("PASS three running plugins, updated alias and label, guest denied")
