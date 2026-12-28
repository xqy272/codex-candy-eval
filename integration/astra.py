"""Only for run_host.py --astra-fixture. No production URL or existing secrets."""
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

from native_client import Client, ROOT, WORK

c = Client()
assert c.control.get("astra_fixture") and not c.api("/api/admin/accounts")["items"]
def package(directory):
    manifest = json.loads((ROOT / directory / "plugin.json").read_text(encoding="utf-8"))
    return ROOT / f"dist/{manifest['publisher']}.{manifest['name']}-{manifest['version']}-x86_64-unknown-linux-gnu.tar.gz"


print("CPR", c.api("/api/admin/system/version")["version"], flush=True)
# Older sibling releases have their own host ceilings. Keep the combined test on supported hosts.
siblings = [] if "--standalone" in sys.argv else [".", "plugins/pool-insights"]
for directory in siblings:
    c.install(package(directory))
archive = ROOT / "dist/cloudops.codex-astra-router-1.4.14-x86_64-unknown-linux-gnu.tar.gz"
incomplete = "--incomplete" in sys.argv
upgrade = "--upgrade" in sys.argv or incomplete
current = package("plugins/astra-router")
from47 = "--from47" in sys.argv
from46 = "--from46" in sys.argv
from45 = "--from45" in sys.argv
from15 = "--from15" in sys.argv
from16 = "--from16" in sys.argv
from44 = "--from44" in sys.argv
from43 = "--from43" in sys.argv
from18 = "--from18" in sys.argv
from17 = "--from17" in sys.argv or from18 or from43 or from44 or from45 or from46 or from47
prior = "1.4.47" if from47 else "1.4.46" if from46 else "1.4.45" if from45 else "1.4.44" if from44 else "1.4.43" if from43 else "1.4.18" if from18 else "1.4.17" if from17 else "1.4.15" if from15 else "1.4.16"
previous = ROOT / f"dist/cloudops.codex-astra-router-{prior}-x86_64-unknown-linux-gnu.tar.gz"
installed, digest = c.install(previous if from15 or from16 or from17 else archive if upgrade else current)
c.page_id = "codex-astra-router"
instances = "/api/admin/plugins/instances"
item = next(i for i in c.api(instances) if i["artifactSha256"] == digest)
assert item["running"] != upgrade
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


toggle(upgrade)


def client(name):
    return c.api("/api/admin/client-keys/create", {"name": name, "groupIds": [],
                 "maxConcurrency": 8, "requestsPerMinute": 0})


owner, guest = client("owner"), client("guest")
configuration = {"alias": alias, "displayName": label, "upstreamModel": real,
                 "accountIds": [account], "clientKeyIds": [owner["id"]]}
def instance():
    return next(i for i in c.api(instances) if i["id"] == item["id"])


def snapshot():
    code, data = c.route("api/snapshot", {})
    assert code == 200, (code, data.get("error"))
    return data


def save(config, version=None, expected=200):
    code, data = c.route("api/save", {"config": config, "version": version})
    assert code == expected, (code, data.get("error"))
    return data


if upgrade:
    if not incomplete:
        c.api(instances + "/update", {"id": item["id"], "instance": {
            **{k: item[k] for k in ("name", "artifactSha256", "bindings")},
            "configuration": configuration, "enabled": True, "expectedRevision": item["revision"]}})
    _, target = c.install(current)
    c.api(instances + "/switch-version", {"id": item["id"], "target": {
        "artifactSha256": target, "expectedRevision": instance()["revision"]}})
    if incomplete:
        after = instance()
        if not after["enabled"]:
            c.api(instances + "/update", {"id": item["id"], "instance": {
                **{k: after[k] for k in ("name", "artifactSha256", "bindings", "configuration")},
                "enabled": True, "expectedRevision": after["revision"]}})
        print("PASS unconfigured 1.4.14 can enable after switch", flush=True)
    else:
        assert snapshot()["config"] == configuration
        print("PASS upgrade with prior selection", flush=True)
if not upgrade or incomplete:
    first = snapshot()
    assert len(first["accounts"]) == len(first["keys"]) == 2, (len(first["accounts"]), len(first["keys"]))
    assert first["config"]["accountIds"] == first["config"]["clientKeyIds"] == []
    assert first["version"] is None and owner["plaintextKey"] not in json.dumps(first)
    save({**configuration, "accountIds": ["not-an-account"]}, expected=400)
    save({**configuration, "clientKeyIds": []}, expected=400)
    print("PASS fresh installation and invalid selections", flush=True)
running=instance()
assert running["running"], running.get("loadError")
assert sum(i["running"] for i in c.api(instances)) == 1 + len(siblings)
def check_bindings():
    assert {b["stage"] for b in instance()["bindings"]} == {
        "http", "request", "attempt", "scheduling", "retry"}


if not (from15 or from16 or from17):
    check_bindings()
if "--browser" in sys.argv:
    (WORK / "astra-instance").write_text(item["id"])
    print("Ready for browser", flush=True)
    sys.exit(0)
stored = save(configuration)
save(configuration, expected=409)
assert stored["version"] == snapshot()["version"]
toggle(True)


def request(model=None, key=owner, stream=False, catalog="/v1/models?client_version=0.178.0"):
    path = "/v1/responses" if model else catalog
    payload = json.dumps({"input": [{"role": "user", "content": "fixture"}],
                          "instructions": "B" if model == alias else "AA",
                          "model": model, "store": False, "stream": stream}).encode() if model else None
    req = urllib.request.Request(c.base + path, data=payload, headers={
        "Content-Type": "application/json", "Authorization": "Bearer " + key["plaintextKey"]})
    if not model:
        req.add_header("X-Cpr-Astra-Catalog-Call", "1")
        req.add_header("Accept-Encoding", "gzip, deflate")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(req, timeout=30) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        body = e.read()
        if e.code == 429 and b'community_rate_limited' in body:
            assert int(e.headers.get('Retry-After', '0')) > 0, e.headers.get('Retry-After')
        return e.code, body


def ledger():
    # Wait for the fixture writer to publish a new snapshot. Never repeat a request.
    path = WORK / "upstream-observations.json"
    observed = set()
    for _ in range(100):
        try:
            observed.add(path.stat().st_mtime_ns)
            if len(observed) >= 3:
                return [(row["account"], row["model"]) for row in
                        json.loads(path.read_text())["timeline"]]
        except FileNotFoundError:
            pass  # WSL may briefly lose the directory entry during replacement.
        time.sleep(.05)
    raise TimeoutError("No new simulated upstream ledger")


def handshake(model, key=owner):
    headers = {"Connection": "Upgrade", "Upgrade": "websocket", "Sec-WebSocket-Version": "13",
               "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ==",
               "Authorization": "Bearer " + key["plaintextKey"]}
    if model is not None:
        headers["X-Codex-Turn-Metadata"] = json.dumps({"request_kind": "sampling", "model": model})
    conn = http.client.HTTPConnection(urllib.parse.urlsplit(c.base).netloc, timeout=8)
    try:
        conn.request("GET", "/v1/responses", headers=headers)
        with conn.getresponse() as resp:
            if resp.status == 426:
                assert not resp.getheader("Sec-WebSocket-Accept") and not resp.getheader("Upgrade")
                assert json.load(resp)["error"]["code"] == "websocket_unavailable"
            elif resp.status == 101:
                assert resp.getheader("Sec-WebSocket-Accept") == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
            return resp.status
    finally:
        conn.close()

if "--switch" in sys.argv:
    assert request(alias)[0] == 200 and ledger()[-1] == ("B", real)
    custom = instance()
    for binding in custom["bindings"]:
        binding["order"] = 7
    c.api(instances + "/update", {"id": item["id"], "instance": {
        **{k: custom[k] for k in ("name", "artifactSha256", "bindings", "configuration")},
        "enabled": True, "expectedRevision": custom["revision"]}})
    original = instance()["bindings"]

    def switch(enable, version):
        status, result = c.route("api/switch", {"enable": enable, "version": version})
        assert status == 200, (status, result.get("error"))
        return result

    switch(False, stored["version"])
    stopped = snapshot()
    assert instance()["bindings"] == []
    assert handshake(alias) == 101
    code, catalog = request(catalog="/v1/models")
    assert code == 200 and alias.encode() not in catalog
    assert request(real)[0] == 200 and ledger()[-1] == ("A", real)
    assert c.route("api/save", {"version": stopped["version"], "config": configuration})[0] == 400
    assert stopped["lifecycle"] == {"detached": True, "stopped": True, "restoreCount": 1}
    assert c.route("api/switch", {"enable": True, "version": stored["version"]})[0] == 409
    assert switch(True, stopped["version"])["complete"]
    assert instance()["bindings"] == original
    resumed = snapshot()
    assert resumed["lifecycle"] is None and resumed["config"] == stored["config"]
    assert next(a for a in resumed["accounts"] if a["id"] == account)["enabled"]
    assert handshake(alias) == 426
    assert request(alias)[0] == 200 and ledger()[-1] == ("B", real)
    toggle(False)
    switch(False, resumed["version"])
    disabled = snapshot()
    assert disabled["lifecycle"]["restoreCount"] == 0
    switch(True, disabled["version"])
    assert not next(a for a in snapshot()["accounts"] if a["id"] == account)["enabled"]
    print("PASS detached and restored, original disabled preserved")
    sys.exit(0)


if from15:
    for _ in range(25):
        status, body = request()
        if status != 503:
            break
        time.sleep(.4)
    assert status == 502 and json.loads(body)["error"]["code"] == "middleware_failed", (status,len(body))
    for _ in range(30):
        status, body = request(catalog="/v1/models")
        if status == 200 and real.encode() in body:
            break
        time.sleep(.4)
    assert status == 200 and alias.encode() in body, (status, body[:200])
    print("Confirmed old directory failure on identical upstream", flush=True)
if from16:
    assert handshake(alias) == 101
    print("Confirmed 1.4.16 accepts alias upgrade", flush=True)
if from47:
    toggle(False)
    subprocess.run([sys.executable, str(ROOT / "integration/switch-host.py"), "0", "3.70.0"], check=True)
    c = Client()
    c.page_id = "codex-astra-router"
    assert not instance()["running"]
if from15 or from16 or from17:
    _, target = c.install(current)
    c.api(instances + "/switch-version", {"id": item["id"], "target": {
        "artifactSha256": target, "expectedRevision": instance()["revision"]}})
    check_bindings()
    assert snapshot()["config"] == configuration and snapshot()["version"] == stored["version"]
    if from47:
        toggle(True)
    print("PASS", prior, "upgrade, bindings, configuration and private state version", flush=True)

def checkins(body=None, expected=200):
    code, data = c.route("api/checkins", body or {})
    assert code == expected, (code, data.get("error"))
    return data


directory = snapshot()
assert all(a["credential"] in ("ready", "unknown", "expired", "invalid", "banned") for a in directory["accounts"])
assert all("credential" not in k for k in directory["keys"])
initial = checkins()
assert initial["version"] is None and initial["tracked"] == []
track = dict(accountId=account, action="track", version=None, day=initial["day"])
checkins({**track, "accountId": next(a["id"] for a in accounts if a["id"] != account)}, 400)
checkins({**track, "day": initial["day"] - 1}, 409)
checkins({**track, "unexpected": True}, 400)
tracked = checkins(track)
checkins(track, 409)
confirmed = checkins({**track, "version": tracked["version"], "action": "confirm"})
assert confirmed["tracked"] == [dict(id=account, confirmed=True)]
assert snapshot()["version"] == stored["version"]
print("PASS manual check-in, stale dates, conflicts, scope, independent routing state", flush=True)
if "--matrix" in sys.argv:
    versions = sys.argv[sys.argv.index("--matrix")+1:]
    assert versions, "--matrix requires registered host versions"
    for index, version in enumerate(versions):
        subprocess.run([sys.executable, str(ROOT / "integration/switch-host.py"), str(index), version], check=True)
        c = Client()
        c.page_id = "codex-astra-router"
        check_bindings()
        assert instance()["running"] and sum(i["running"] for i in c.api(instances)) == 1 + len(siblings)
        after = snapshot()
        assert after["config"] == configuration and after["version"] == stored["version"]
        assert checkins()["tracked"] == confirmed["tracked"]
        assert handshake(alias) == 426
        print("PASS", version, "preserved settings, check-ins, bindings and alias fallback", flush=True)
undone = checkins({**track, "version": confirmed["version"], "action": "undo"})
assert undone["tracked"] == [dict(id=account, confirmed=False)]
assert checkins({**track, "version": undone["version"], "action": "remove"})["tracked"] == []
assert handshake(alias) == 426
assert handshake(real) == handshake(None) == 101
assert handshake(alias, {"plaintextKey": "invalid-fixture-key"}) == 401
assert not ledger()
print("PASS alias 426, ordinary and missing model 101, invalid key 401, zero upstream calls", flush=True)

for _ in range(25):
    status, body = request()
    if status == 200 and alias.encode() in body:
        break
    time.sleep(0.4)
assert status == 200 and alias.encode() in body, (status, len(body))

models = {m["slug"]: m for m in json.loads(body)["models"]}
assert models[alias] == {**models[real], "display_name": label, "slug": alias}
assert models[real]["display_name"] != label
print("PASS catalog bytes",len(body),flush=True)
if size := c.control.get("catalog_padding"):
    assert len(models) == 5 and len(json.loads(body)["models"]) == 5
    assert all(m["base_instructions"] == "A"*size for m in models.values())
    (WORK / f"astra-catalog-{size}.json").write_bytes(body)
    with ThreadPoolExecutor(4) as executor:
        results = executor.map(lambda k: request(key=k), [guest,owner]*3)
        for i,(status,body) in enumerate(results):
            assert status == 200 and (alias.encode() in body) == bool(i%2), (status,i,len(body))
    print("PASS intact fields, concurrent guest and owner catalogs", flush=True)
for _ in range(25):
    status, body = request(catalog="/v1/models")
    if status == 200 and real.encode() in body:
        break
    time.sleep(.4)
assert status == 200 and alias.encode() in body, (status,body[:240],real.encode() in body)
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
rows += [("B", real), ("A", real)]
assert ledger() == rows
print("PASS mixed concurrency, disabled pool, upstream 403, no crossover, normal still works")
if "--codex-turn" in sys.argv:
    assert size, "Use --catalog-padding 50000 or larger for this test"
    subprocess.run([os.environ.get("FIXTURE_PYTHON", sys.executable), "-X", "utf8",
                    "integration/astra-codex.py", os.environ["FIXTURE_CODEX"], "--fixture-turn",
                    "--padding", str(size)], input=owner["plaintextKey"]+"\n", text=True,
                   cwd=ROOT, check=True, timeout=55)
    rows.append(("B", real))
    assert ledger() == rows
    print("PASS exactly one Codex generation on B", flush=True)
alias = "astra-community"
configuration.update(alias=alias, displayName="自选公益线路")
updated = save(configuration, stored["version"])
save({**configuration, "accountIds": [next(a["id"] for a in accounts if a["id"] != account)]},
     updated["version"], expected=400)
c.api(instances+"/disable", {"id": item["id"]})
disabled=instance()
c.api(instances + "/update", {"id": item["id"], "instance": {
    **{k: disabled[k] for k in ("name", "artifactSha256", "bindings", "configuration")},
    "enabled": True, "expectedRevision": disabled["revision"]}})
status, body = request()
assert status == 200 and b"gpt-6.3-astra-free" not in body
assert any(m["slug"] == alias and m["display_name"] == "自选公益线路" for m in json.loads(body)["models"])
assert request(alias, guest)[0] >= 400
assert ledger() == rows
assert request(alias)[0] == 200 and ledger()[-1] == ("B", real)
assert snapshot()["config"] == configuration
assert handshake(alias) == 426 and handshake(real + "-free") == 101
print("PASS", 1 + len(siblings), "running plugins, updated alias and label, guest denied")

if "--multi" in sys.argv:
    sol = "gpt-6.2-sol"
    extra_alias = "sol-public"
    prior_rows = ledger()
    own = next(a["id"] for a in accounts if a["id"] != account)
    assert c.route("api/quota", {"accountId": own})[0] == 400
    assert c.route("api/outcomes", {"accountId": own})[0] == 400
    code, facts = c.route("api/quota", {"accountId": account})
    assert code == 200 and facts == {"observed": None}, (code, list(facts))
    print("PASS quota snapshot has no fabricated balance, own pool excluded", flush=True)
    cid, = c.api("/api/admin/accounts/import", {"provider":"openai", "data":{
        "authentication_kind":"api_key", "name":"Fixture C", "transport":"http",
        "base_url":"http://127.0.0.1:18381/v1", "api_key":"fixture-upstream-c"}})["accountIds"]
    route = dict(upstreamModel=sol, alias=extra_alias, displayName="Sol 公益", accountIds=[cid])
    sites = [dict(name="Astra", accounts=[account], paused=True), dict(name="Sol", accounts=[cid])]
    config = dict(configuration, accountIds=[account,cid],primaryAccountIds=[account],extraModels=[route],
                  limits=dict(sites=sites,retries=1,recoverySeconds=10))
    revision = snapshot()["version"]
    for changes in [dict(alias=real),dict(accountIds=[own]),dict(accountIds=[account])]:
        save(dict(config,extraModels=[dict(route,**changes)]),revision,expected=400)
    save(config,revision)
    assert snapshot()["config"]["extraModels"]==[route]
    assert handshake(extra_alias)==426 and handshake(sol)==101
    assert request(extra_alias,guest)[0]>=400
    assert request(alias)[0]==403
    for path in ("/v1/models", "/v1/models?client_version=0.178.0"):
        status, body=request(catalog=path)
        assert status==200 and extra_alias.encode() in body and alias.encode() in body, (status,len(body))
        assert extra_alias.encode() not in request(key=guest,catalog=path)[1]
    assert ledger()==prior_rows
    status,body=request(extra_alias,stream=True)
    assert status==200 and b"response.completed" in body, status
    assert request(sol)[0]==200
    assert ledger()==prior_rows+[("C",sol),("A",sol)]
    print("PASS multi-model access, catalogs, 426, pause scope and SSE destination",flush=True)
    cut=WORK/"astra-cut"
    for attempt,kind in enumerate(("missing_terminal","truncate"),1):
        try:
            cut.write_text(kind)
            try:
                status,body=request(extra_alias,stream=True)
            except http.client.IncompleteRead as e:
                status,body=200,e.partial
            print(kind,status,"delta",b"response.output_text.delta" in body,"completed",b"response.completed" in body,flush=True)
            assert b"response.output_text.delta" in body and b"response.completed" not in body
            assert ledger()==prior_rows+[("C",sol),("A",sol)]+[("C",sol)]*attempt
        finally:
            cut.unlink(missing_ok=True)
        for _ in range(20):
            code, out = c.route("api/outcomes", {"accountId": cid})
            assert code == 200 and out["complete"], (code, out)
            if out["success"] + out["failed"] + out["incomplete"] + out["cancelled"] >= 1+attempt:
                break
            time.sleep(.25)
        print("C ledger", out, flush=True)
        if kind=="missing_terminal":
            # CPR 3.65.0 counts clean EOF as success despite the absent terminal event.
            assert out["success"]==2 and out["lastIssue"] is None
        else:
            assert out["success"]==2 and out["failed"]+out["incomplete"]+out["cancelled"]==1 and out["lastIssue"]
    sites[0].pop("paused")
    config["limits"]["sites"]=[dict(name="combined",accounts=[account,cid],perMinute=1)]
    save(config,snapshot()["version"])
    assert request(alias)[0]==200
    assert request(extra_alias)[0]==429
    assert ledger()==prior_rows+[("C",sol),("A",sol),("C",sol),("C",sol),("B",real)]
    print("PASS partial stream not replayed and shared site cap across models",flush=True)
    sys.exit(0)

if "--limits" in sys.argv:
    # Keep A available throughout. No failure may escape to it.
    marker = WORK / "astra-error"
    limits = dict(recoverySeconds=10, retries=1, rotations=1, queueSeconds=3, retryAfterSeconds=5,
                  noQueueSwitch=True, shareGuardianLimit=True,
                  sites=[dict(name="B", accounts=[account], cooldownSeconds=30, failureThreshold=2)])
    def protect():
        save(dict(configuration, limits=limits), snapshot()["version"])
        assert snapshot()["config"]["limits"]["retries"] == limits["retries"]

    limits["sites"][0]["paused"] = True
    protect()
    assert snapshot()["config"]["limits"]["sites"][0]["paused"]
    before = ledger()
    for stream in (False, True):
        status, body = request(alias, stream=stream)
        assert status == 403 and b"community_sites_paused" in body, (status, body[:100])
    assert ledger() == before
    assert request(real)[0] == 200 and ledger() == before + [("A", real)]
    limits["sites"][0].pop("paused")
    protect()
    assert request(alias)[0] == 200 and ledger() == before + [("A", real), ("B", real)]
    print("PASS pause rejects HTTP and SSE locally, own pool stays live, resume dispatches to B", flush=True)
    limits["sites"][0]["name"] = "errors"
    protect()
    before = ledger()
    if "--quota" in sys.argv:
        try:
            marker.write_text("quota")
            status, _ = request(alias)
            activity = snapshot()["activity"][0]
            print("Quota response", status, activity, flush=True)
            assert ledger() == before + [("B", real)]
            assert activity["status"] == 429 and activity["cooling"]
            assert activity.get("reason") == "quota_exhausted"
            assert request(alias)[0] == 429 and ledger() == before + [("B", real)]
            assert request(real)[0] == 200 and ledger()[-1] == ("A", real)
            print("PASS quota rejection, no replay, cooldown and separate own pool", flush=True)
        finally:
            marker.unlink(missing_ok=True)
        sys.exit(0)
    try:
        marker.write_text("503")
        status, body = request(alias)
        activity = snapshot()["activity"]
        print("503 result", status, activity, flush=True)
        assert ledger() == before + [("B", real)] * 2
        assert activity[0]["cooling"] and activity[0]["count"] == 2
        status, body = request(alias)
        assert status == 429 and b"community_rate_limited" in body, (status, body[:150])
        assert request(alias, stream=True)[0] == 429
        assert ledger() == before + [("B", real)] * 2
        print("PASS 1 retry, 2 attempts, shared cooldown and local 429", flush=True)
        limits.update(retries=0, sites=[dict(name="no-retry", accounts=[account], cooldownSeconds=30)])
        protect()
        before = ledger()
        assert request(alias)[0] >= 400
        assert ledger() == before + [("B", real)]
        print("PASS zero retries", flush=True)
        marker.write_text("429")
        status, body = request(alias)
        print("429 result", status, snapshot()["activity"], flush=True)
        assert status == 429 and snapshot()["activity"][0]["cooling"]
        assert snapshot()["activity"][0]["reason"] == "rate_limited"
        assert ledger() == before + [("B", real)] * 2
    finally:
        marker.unlink(missing_ok=True)
    assert request(real)[0] == 200 and ledger()[-1] == ("A", real)
    # Add two healthy accounts sharing a single budget alongside the cooling site.
    extra = []
    for letter in "CD":
        ids = c.api("/api/admin/accounts/import", {"provider": "openai", "data": {
            "authentication_kind": "api_key", "name": "Fixture " + letter,
            "base_url": "http://127.0.0.1:18381/v1", "api_key": "fixture-upstream-" + letter.lower(),
            "transport": "http"}})["accountIds"]
        assert len(ids) == 1
        extra.extend(ids)
    configuration["accountIds"] = [account, *extra]
    limits["sites"].append(dict(name="shared", accounts=extra, perMinute=2))
    protect()
    before = ledger()
    with ThreadPoolExecutor(8) as executor:
        wave = list(executor.map(request, [alias]*16))
    added = ledger()[len(before):]
    failures = [(status, json.loads(body)["error"]["code"]) for status, body in wave if status != 200]
    print("Wave failures", failures, "starts", added, flush=True)
    assert set(failures) <= {(403, "policy_denied"), (429, "community_rate_limited")}, failures
    assert len(added) == 2 and all(a in "CD" and m == real for a, m in added)
    assert sum(code == 200 for code, _ in wave) == 2
    status, body = request(alias)
    assert status == 429 and b"community_rate_limited" in body
    assert request(alias, guest)[0] != 429 and ledger() == before + added
    print("PASS 16 concurrent submissions, two shared starts, no crossover", flush=True)

if "--no-http" in sys.argv or "--isolation" in sys.argv:
    current_instance = instance()
    only_core = [b for b in current_instance["bindings"] if b["stage"] != "http"]
    c.api(instances + "/update", {"id": item["id"], "instance": {
        **{k: current_instance[k] for k in ("name", "artifactSha256", "configuration")},
        "bindings": only_core, "enabled": True, "expectedRevision": current_instance["revision"]}})
    assert {b["stage"] for b in instance()["bindings"]} == {"request", "scheduling", "attempt", "retry"}
    for path in ("/v1/models", "/v1/models?client_version=0.178.0"):
        status, body = request(catalog=path)
        print("Native catalog", path, status, "alias", alias.encode() in body, "label", "自选公益线路".encode() in body)
        assert status == 200 and alias.encode() in body and alias.encode() not in request(key=guest, catalog=path)[1]
    assert handshake(alias) == 101
    before = ledger()
    assert request(alias, stream=True)[0] == 200 and request(real)[0] == 200
    assert request(alias, guest)[0] >= 400
    actual = ledger()
    assert actual == before + [("B", real), ("A", real)], (before, actual)
    print("PASS no HTTP binding, explicit SSE and normal isolation")

if "--isolation" in sys.argv:
    # Only this fresh host, with a dedicated own-only key. The original owner and
    # guest are unrestricted in CPR, so BOTH must remain in the four bindings.
    import hashlib
    import signal
    import tarfile
    from pathlib import Path

    group = c.api("/api/admin/account-groups/create", dict(
        name="Private", description="", color="#FFFFFFFF",
        modelAccess=dict(mode="allowlist", models=[real])))["id"]
    private = next(a["id"] for a in accounts if a["id"] != account)
    c.api("/api/admin/accounts/update", dict(accountId=private, enabled=True,
          concurrencyLimit=None, weight=1, groupIds=[group],
          modelAccess=dict(mode="allowlist", models=[real])))
    own = c.api("/api/admin/client-keys/create", dict(name="own-only", groupIds=[group],
                maxConcurrency=8, requestsPerMinute=0))
    previous = instance()
    scoped = [dict(b, clientKeyIds=[owner["id"], guest["id"]]) for b in previous["bindings"]]
    c.api(instances + "/update", {"id": item["id"], "instance": {
        **{k: previous[k] for k in ("name", "artifactSha256", "configuration")},
        "bindings": scoped, "enabled": True, "expectedRevision": previous["revision"]}})

    def probe():
        return (c.raw("/api/admin/settings")[0], request(real, own)[0],
                request(real)[0], request(alias)[0])

    assert probe() == (200, 200, 200, 200)
    assert request(alias, guest)[0] >= 400
    host = Path("/proc") / str(int(c.control["fixture_pid"]))
    root = Path(c.control["root"])
    with tarfile.open(current) as package:
        digest = hashlib.sha256(package.extractfile("bin/plugin").read()).digest()

    def children():
        if not root.name.startswith("cpr-eval-") or (host / "cwd").resolve() != root:
            raise RuntimeError("Not the local fixture")
        ids = set()
        for path in host.glob("task/*/children"):
            try:
                ids.update(map(int, path.read_text().split()))
            except FileNotFoundError:
                continue
        return [pid for pid in ids if hashlib.sha256(Path(f"/proc/{pid}/exe").read_bytes()).digest() == digest]

    target, = children()
    fd = os.pidfd_open(target)
    try:
        if children() != [target]:
            raise RuntimeError("Fixture process changed")
        signal.pidfd_send_signal(fd, signal.SIGTERM)
    finally:
        os.close(fd)
    time.sleep(.1)
    outage = probe()
    assert outage == (200, 200, 502, 502), outage
    for _ in range(40):
        time.sleep(.5)
        if children() and probe() == (200, 200, 200, 200):
            break
    else:
        raise TimeoutError("Fixture plugin did not recover")
    print("PASS scoped outage", outage, "and recovery", flush=True)
