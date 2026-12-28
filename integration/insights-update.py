"""Exercise CPR's remote installer on loopback only, starting with the uploaded pool 1.4.48."""
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread
import hashlib
import json
import subprocess
import sys
import time
from native_client import Client, WORK, ROOT

client = Client()
assert client.control.get("pool_quota_fixture") and client.control.get("cache_fixture")
client.page_id = "codex-pool-insights"
state_path = WORK / "state.json"
state = json.loads(state_path.read_text())
plugin = "cloudops.codex-pool-insights"
prefix = "/api/admin/plugins/"
target = "x86_64-unknown-linux-gnu"
old = ROOT / f"dist/{plugin}-1.4.48-{target}.tar.gz"
version = json.loads((ROOT / "plugins/pool-insights/plugin.json").read_text())["version"]
archive = ROOT / f"dist/{plugin}-{version}-{target}.tar.gz"
payload = archive.read_bytes()
digest = hashlib.sha256(payload).hexdigest()
assert digest == archive.with_name(archive.name + ".sha256").read_text().split()[0]


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        assert self.path == "/pool.tar.gz"
        self.send_response(200)
        self.send_header("Content-Type", "application/gzip")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def ledger():
    time.sleep(1.2)
    data = json.loads((WORK / "upstream-observations.json").read_text())
    return len(data["models"]), len(data["quota_reads"])


before = ledger()
instances = client.api(prefix + "instances")
if not any(i["artifactSha256"] == hashlib.sha256(old.read_bytes()).hexdigest() for i in instances):
    client.install(old)
source = client.extension()["target"]
assert source["artifactSha256"] == hashlib.sha256(old.read_bytes()).hexdigest()
scope = {"clientKeyId": state["poolSourceId"]}
code, snapshot = client.route("api/snapshot", scope)
assert code == 200 and len(snapshot["rows"]) == 3
code, initial = client.route("api/views", {})
assert code == 200 and initial["items"] == []
filters = {"items": [{"name":"Key fixture", "key":scope["clientKeyId"],"plan":"*","activity":"all","group":"","ids":[]}, {"name": "Fixture", "key": scope["clientKeyId"], "plan": "*", "activity": "active",
                       "group": snapshot["bindings"][0], "ids": [snapshot["rows"][0]["id"]]}], "version": None}
code, result = client.route("api/views", filters)
assert code == 200 and result["items"] == filters["items"]
# Create the original v1.4.48 price record before the same-instance switch.
ids = [r["id"] for r in snapshot["rows"]]
code, usage = client.route("api/usage", scope)
assert code == 200
models = sorted({g["model"] for g in usage["groups"]})
config = dict(purchase=dict(price=60, days=30), overrides={ids[0]: dict(price=90, days=30)},
              fixed=30, risk=0, sale=0.15, billed=[state["poolSourceId"]],
              manual=[dict(model=m, standard=[10, 1, 20, 0], long=[20, 2, 30, 0]) for m in models])
price_request = dict(config=config, version=None, backfill=False)
assert client.route("api/rates", {**price_request, "config": dict(config, risk=-1)})[0] == 409
code, saved = client.route("api/rates", price_request)
assert code == 200 and saved["version"] and saved["versions"][0]["config"] == config, (code, list(saved))
assert client.route("api/rates", price_request)[0] == 409
assert client.route("api/rates", {})[1] == saved
# Register the real 1.4.48 record on G, then compare the same state after switching.
legacy_req = dict(id=state["poolAccounts"]["G"],offset=480)
code, legacy = client.route("api/lifespan",legacy_req)
assert code==200
legacy_entry = dict(start=legacy["today"]-34,last=None,offset=480,price=60,days=None,
                    grace=0,cards=0,cardCost=0)
assert client.route("api/lifespan",dict(**legacy_req, purchase=legacy_entry,version=None))[0]==200
subprocess.run([sys.executable, str(ROOT / "integration/switch-host.py"), "0", "3.70.0"], check=True)
client = Client()
client.page_id = "codex-pool-insights"
with HTTPServer(("127.0.0.1", 0), Fixture) as server:
    Thread(target=server.serve_forever, daemon=True).start()
    location = {"kind": "url", "url": f"http://127.0.0.1:{server.server_port}/pool.tar.gz"}
    client.api(prefix + "update-sources", {"pluginId": plugin, "source": location,
               "policy": {"kind": "manual"}, "outboundProxyId": None})
    request = {"credentialIds": [], "outboundProxyId": None, "location": {**location, "sha256": digest}}
    verified = client.api(prefix + "artifacts/verify", {**request, "expectedPluginId": plugin})
    assert verified["metadata"]["sha256"] == digest and verified["metadata"]["version"] == version
    client.api(prefix + "artifacts/install", {**request, "pluginId": plugin, "version": version})
    server.shutdown()
item = next(i for i in client.api(prefix + "instances") if i["id"] == source["instanceId"])
assert item["artifactSha256"] == source["artifactSha256"] and not item["running"]
client.api(prefix + "instances/switch-version", {"id": item["id"], "target": {
    "artifactSha256": digest, "expectedRevision": item["revision"]}})
assert client.extension()["target"]["artifactSha256"] == digest
assert client.extension()["target"]["instanceId"] == item["id"]
state.update(insightsId=item["id"], insightsDigest=digest)
state_path.write_text(json.dumps(state))
print("PASS remote verification, install and explicit same-instance switch", digest, flush=True)
scope = {"clientKeyId": state["poolSourceId"]}
code, snapshot = client.route("api/snapshot", scope)
assert code == 200 and len(snapshot["rows"]) == 3
assert all(not v["work"] for r in snapshot["rows"] for v in (r["activity"] or {}).values())
print("profiles, plans, groups, bindings", sum(bool(r["profile"]) for r in snapshot["rows"]),
      sum(bool((r["profile"] or {}).get("plan")) for r in snapshot["rows"]),
      sum(bool(r["groups"]) for r in snapshot["rows"]), len(snapshot["bindings"] or []), flush=True)
assert snapshot["bindings"] and all(r["profile"] and r["groups"] for r in snapshot["rows"])
code, usage = client.route("api/usage", scope)
assert code == 200 and len(usage["activity"]) == 3
assert sum(sum(a["hours"]) for a in usage["activity"].values()) == 3
assert all(a["succeeded"] == 1 for a in usage["activity"].values())
for active in usage["activity"].values():
    assert len(active["hours"]) == 24
    issues = active["issues"]
    assert all(0 <= int(i) < 24 and 0 <= sum(v) <= active["hours"][int(i)] for i,v in issues.items())
    assert sum(active["hours"]) == active["succeeded"] + sum(map(sum,issues.values()))
code, anomalies = client.route("api/usage", {**scope, "end": usage["end"],
    "anomalies": {"minimum": 100000, "offset": 0, "ids": [r["id"] for r in snapshot["rows"]]}})
assert code == 200 and anomalies["anomalyCount"] == len(anomalies["anomalies"]) == 1
outside = state["accounts"][0]["account_id"]
assert client.route("api/usage", {**scope, "anomalies": {"minimum": 10000, "offset": 0, "ids": [outside]}})[0] == 409
code, history = client.route("api/history", {**scope, "end": snapshot["end"], "ids": [r["id"] for r in snapshot["rows"]]})
assert code == 200 and all(len(v) == 6 for r in history["rows"] for v in r["week"]["increases"])
assert any(r["week"]["increases"] for r in history["rows"])
assert client.route("api/views", filters)[0] == 409
assert client.route("api/views", {})[1] == result
assert ledger() == before
print("PASS activity, saved views, write conflict, no extra upstream traffic")


# Read-only scope validation does not reach the upstream fixture.
assert client.route("api/refresh", {**scope, "accountIds": [outside]})[0] == 409
row = next(r for r in snapshot["rows"] if r["id"] == state["poolAccounts"]["G"])
account = row["id"]
for _ in range(2):
    timestamp = row["quota"]["observed"]
    code, refreshed = client.route("api/refresh", {**scope, "accountIds": [account]})
    assert code == 200 and refreshed["results"][account] == "updated", (code,refreshed.get("results",{}).get(account))
    receipt = refreshed["receipts"][account]
    assert receipt["before"] == timestamp and receipt["observed"] > timestamp
    code, latest = client.route("api/snapshot", {})
    assert code == 200
    row = next(r for r in latest["rows"] if r["id"] == account)
    assert row["quota"]["observed"] == receipt["observed"]
    assert row["checkedAt"] == latest["end"]
    assert row["activity"]["week"] == {"work": {}, "unknown": False}
assert ledger() == (before[0], before[1]+2)
code, cached = client.route("api/snapshot", {"preferCache": True})
assert code == 200 and cached.get("cached") and cached["end"] == latest["end"]
assert not client.route("api/snapshot", {**scope, "preferCache": True})[1].get("cached")
assert client.route("api/maintenance", {})[1]["enabled"] is False
assert ledger() == (before[0], before[1]+2)
print("PASS re-entry reuses pool snapshot only for matching scope with no extra quota reads")
print("PASS two explicit refreshes advanced the shared snapshot with exactly two quota reads")

# The historical filter can recover usage without touching an upstream.
code, restored=client.route("api/lifespan",dict(id=state["poolAccounts"]["F"],archived=True,recover=True,offset=480))
assert code==200 and restored["recovery"]=="found" and restored["tokens"]>0 and restored["success"]==2,(code,restored.get("recovery"))
assert restored["identity"]["label"]=="Pool F" and restored["formerPrice"]["days"]==30
assert client.route("api/lifespan",dict(id="never-seen",archived=True,recover=True,offset=480))[0]==409
assert client.route("api/lifespan",dict(id=account,archived=True,recover=True,offset=480,purchase=legacy_entry))[0]==409
assert ledger()==(before[0],before[1]+2)
print("PASS single-ID recovery, name, last named price and no new upstream reads")
# Price the synthetic model independently from CPR's unchanged billing settings.
code, rates = client.route("api/rates", {})
assert code == 200 and rates["version"] == saved["version"]
ids = [r["id"] for r in snapshot["rows"]]
print("catalog models", len(rates["catalog"] or {}), "auth kinds", [r["profile"]["auth"] for r in snapshot["rows"]], flush=True)
assert rates["catalog"] and "gpt-6.3-astra" in rates["catalog"]
assert client.route("api/economics", {**scope, "ids": [outside]})[0] == 409
assert client.route("api/economics", {"ids": ids, "days": 8})[0] == 409
assert client.route("api/economics", {"ids": ids, "hours": 6})[0] == 409
assert client.route("api/economics", {"ids": ids, "hours": 5, "days": 7})[0] == 409
for period, hours, bins in [({"hours": 5}, 5, 5), ({"days": 1}, 24, 24), ({"days": 7}, 168, 7)]:
    code, report = client.route("api/economics", {**period, "ids": ids, "estimate": True})
    assert code == 200 and report["end"] - report["start"] == hours * 3600000
    assert all(0 <= int(bucket) < bins for bucket in report["hourly"])
    assert sum(v["requests"] for v in report["hourly"].values()) == report["traffic"]["requests"]
print("PASS summary cutoff and traffic buckets agree for 5h, 24h and 7d")
assert rates == saved
assert client.route("api/rates", price_request)[0] == 409
code, strict = client.route("api/economics", {**scope, "ids": ids, "days": 7, "estimate": False})
assert code == 200 and strict["reasons"] == {"history": 3}
assert sum(g["stats"]["priced"] for g in strict["groups"]) == 0
code, specific = client.route("api/economics", {**scope, "ids": ids, "days": 7, "estimate": True})
assert specific["estimatedBefore"] == saved["versions"][0]["at"]
assert not specific["reasons"] and client.route("api/rates", {})[1] == saved
print("PASS strict 0/3 vs estimated 3/3 before first price with no state mutation")
assert code == 200 and not specific["partial"] and not specific["samples"], (code, list(specific))
assert all(g["key"] == scope["clientKeyId"] for g in specific["groups"])
print("scoped subscriptions", len(specific["plans"]), "models", models, "priced",
      sum(g["stats"]["priced"] for g in specific["groups"]), flush=True)
assert len(specific["plans"]) == 3
assert sum(g["stats"]["priced"] for g in specific["groups"]) == 3
assert sum(g["stats"]["revenue"] for g in specific["groups"]) > 0
code, capacity = client.route("api/economics", {"ids": ids, "days": 7, "window": "capacity", "estimate": True})
assert code == 200 and not capacity["partial"]
pair = capacity["balances"][account]
assert pair["week"]["points"] == 10 and pair["short"]["points"] == 20, pair
assert abs(pair["short"]["value"] - 3.84015) < 1e-8
assert any("eval-pool" in name for name in pair["week"]["models"])
assert pair["short"]["workPoints"] > 0 and pair["week"]["work"] > 0
print("PASS paired quota estimates", flush=True)
for bucket in ("short", "week"):
    code, research = client.route("api/research", dict(ids=ids, days=14, window=bucket))
    assert code == 200 and not research["partial"] and research["rows"], (code, research)
    assert any(g["model"] == "eval-pool" for g in research["groups"])
    assert any(row[3]["points"] > 0 and row[3]["records"] and row[3]["current"] > 0 for row in research["rows"])
assert client.route("api/research", dict(ids=ids, days=14, window="week", **scope))[0] == 409
assert client.route("api/research", dict(ids=ids, days=31, window="week"))[0] == 409
print("PASS scoped model capacity, fixed price and token samples", flush=True)
for window in ["week", "short"]:
    code, report = client.route("api/economics", {"ids": ids + [outside], "window": window, "estimate": True})
    assert code == 200 and not report["partial"] and outside not in report["plans"]
    # G has passed its default 30 days. Only the shared fixed charge remains.
    assert len(report["plans"]) == 3 and report["inferred"] == 2
    assert abs(report["costs"][account] - 1/3) < 0.00001
    for observed in ids:
        if observed == account:
            continue
        row = client.route("api/lifespan", dict(id=observed, offset=0, summary=True))[1]
        price = config["overrides"].get(observed, config["purchase"])
        start = (row["first"] // 86400000) * 86400000
        span = min(report["end"], start + 30 * 86400000) - max(start, report["start"])
        expected = max(0, span) / 86400000 * (price["price"] / 30 + 1 / 3)
        assert abs(report["costs"][observed] - expected) < 1e-6, (expected, report["costs"][observed])
    assert report["samples"] and report["coverage"]["unmatched"]>0
    matched = [row["stats"] for row in report["samples"] if row["id"] == account]
    assert len(matched) == 1 and matched[0]["points"] == (10 if window == "week" else 20), matched
    assert abs(matched[0]["reference"] - 3.84015) < 1e-8 and abs(matched[0]["base"] - 1.9201) < 1e-8
    assert not matched[0]["costGap"] and matched[0]["cost"] > 0
    print("matched", window, len(report["samples"]), "coverage", report["coverage"], flush=True)
assert ledger() == (before[0], before[1]+2)
print("PASS isolated cost history, catalog, scoped revenue and no extra traffic")

assert client.route('api/trends', {**scope, 'ids': [outside], 'window':'traffic'})[0] == 409
assert client.route('api/trends', {**scope, 'ids': ids, 'window':'week'})[0] == 409
for window, expected in [('week',38.4015),('short',19.20075)]:
    code, trend = client.route('api/trends', {'ids':ids, 'days':7, 'window':window})
    assert code == 200 and not trend['partial']
    series = trend['lines']['plus']
    assert series['accounts'] == 1 and abs(series['reference'] - expected) < 1e-7, series
    assert any(row['reference'] for row in series['hours'])
code, traffic = client.route('api/trends', {**scope, 'ids':ids,'window':'traffic','model':'eval-pool'})
assert code == 200 and traffic['lines']['plus']['total']['requests'] == 2, traffic
assert traffic['lines']['plus']['total']['speed'] > 0
life = dict(id=account, offset=480)
code, preview = client.route('api/lifespan',life)
assert code == 200 and preview['active'] >= 1 and preview['success']==2, (code, preview)
assert client.route('api/lifespan',dict(id=outside,offset=480))[0] == 409
today = preview['today']
entry = dict(start=today-34,last=today,days=30,offset=480,price=60,grace=5,cards=1,cardCost=5)
assert preview["purchase"]==legacy_entry and preview["version"]
code, first_book = client.route("api/purchases",dict(offset=480))
assert code==200 and next(r for r in first_book["rows"] if r["id"]==account)["purchase"]==legacy_entry
write = dict(**life,purchase=entry,version=preview["version"])
assert client.route('api/lifespan',write)[0] == 200
assert client.route('api/lifespan',write)[0] == 409
code, actual = client.route('api/lifespan',life)
assert code == 200 and actual['purchase']==entry and actual['cycles'][0]['points']==10
assert not actual['partial'] and not actual['quotaPartial']
batch = dict(ids=list(specific["plans"]), offset=480)
code, reply = client.route("api/lifespan", batch)
assert code == 200 and reply["instance"] == actual["instance"]
rows = reply["rows"]
assert len(rows) == 3
same = next(row for row in rows if row["id"] == account)
for field in ("active", "success", "usage", "cycles", "reference", "priced", "purchase"):
    assert same[field] == actual[field], field
assert same["priced"] and same["reference"] > 0
assert client.route("api/lifespan",dict(batch, ids=[account, outside]))[0] == 409
assert client.route("api/lifespan",dict(batch, purchase=entry))[0] == 409
print("PASS shared delivery scan, single-account parity and read-only scope")
code, quick = client.route("api/lifespan",dict(batch,summary=True))
assert code == 200 and len(quick["rows"])==3
for fast in quick["rows"]:
    original_row=next(r for r in rows if r["id"]==fast["id"])
    assert fast["quotaDeferred"] and not fast["cycles"] and not fast["cacheError"]
    assert fast["scanStart"]>=fast["end"]-2*86400000
    for k in ("success","requests","usage","input","output","active","first","last","priced"):
        assert fast[k]==original_row[k],k
assert client.route("api/purchases",dict(offset=480,exclude=batch["ids"]))[1]["rows"]==[]
print("PASS daily cache replayed less than two days, identical usage, deferred quota and filtered archive")
assert ledger() == (before[0], before[1]+2)
print('PASS previous version price retained, weighted trends, speed, 35-day service entry, reset fee and conflict')

code, full = client.route("api/snapshot", {})
assert code == 200 and full["monitor"]["at"] == full["end"]
assert client.route("api/operations",dict(end=full["end"],days=1,**scope))[0]==409
code, ops = client.route("api/operations",dict(end=full["end"],days=1))
assert code==200 and ops["at"]>=full["end"] and ops["bytes"]<=ops["limit"] and ops["sources"] and ops["quality"]
assert sum(x["traffic"]["requests"] for x in ops["sources"]) >= sum(x["traffic"]["requests"] for x in ops["quality"])
print("PASS monitor, full-pool source totals, scope isolation and quality")
# UTC rollups never include today's partial usage. Exercise instance-local state and CAS.
code, journal = client.route('api/journal', {'action':'sync'})
assert code == 200 and not journal['data']['enabled'] and journal['bytes']==0
code, enabled = client.route('api/journal', {'action':'enable', 'version':None})
assert code == 200 and enabled['data']['enabled'] and enabled['bytes']>0
assert client.route('api/journal', {'action':'sync'})[1]['version']==enabled['version']
assert client.route('api/journal', {'action':'clear','version':None})[0]==409
assert client.route('api/journal', {'action':'rebuild','version':enabled['version'],'days':31})[0]==409
code, rebuilt = client.route('api/journal', {'action':'rebuild','version':enabled['version'],'days':30})
assert code == 200 and all(int(k)<rebuilt['today'] for k in rebuilt['data']['days'])
code, cleared = client.route('api/journal', {'action':'clear','version':rebuilt['version']})
assert code == 200 and not cleared['data']['days'] and not cleared['data']['enabled']
assert client.route('api/rates',{})[1]==saved
code, summary=client.route('api/economics',{'ids':ids,'estimate':True})
assert summary["registered"] == 1
assert summary["purchases"][account] == dict(amount=65,elapsed=35,term=30,estimated=False,closed=True), summary["purchases"][account]
assert set(summary["purchases"]) == set(summary["plans"])
assert not client.route("api/economics",dict(ids=ids,estimate=True,**scope))[1]["purchases"]
assert abs(summary["costs"][account] - (saved['versions'][-1]['config']['fixed']/30/3)) < 0.0001
assert code==200 and summary['traffic']['requests']>0 and summary['traffic']['speed']>0
assert sum(r['requests'] for r in summary['hourly'].values())==summary['traffic']['requests']
code, monthly=client.route('api/trends',{'ids':ids,'window':'week','days':30,'model':'eval-pool'})
assert code==200 and monthly['lines']['plus']['reference']>0
assert client.route('api/trends',{'ids':ids,'window':'traffic','days':31})[0]==409
assert ledger() == (before[0], before[1]+2)
# Dated charges, archive-only entries and compensating replacement.
code, book = client.route("api/purchases", {"offset":480})
assert code == 200 and len(book["rows"])==3, (code,list(book))
assert next(r for r in book["rows"] if r["id"]==account)["cycles"]==actual["cycles"]
daily = next(r for r in book["rows"] if r["id"]==account)
assert len(daily["daily"])==30 and abs(sum(sum(pair) for pair in daily["daily"])-daily["periods"][2])<1e-6
assert client.route("api/purchases", {"offset":480, **scope})[0]==409
assert client.route("api/lifespan", dict(id="unseen",archived=True,offset=480))[0]==409
manual="manual-"+"a"*32
original=dict(start=today-20,last=today-11,reason="banned",days=30,offset=480,price=60,
              charges=[dict(kind="refund",amount=25,day=today)])
purchase_req=dict(id=manual,offset=480,archived=True,purchase=original)
assert client.route("api/lifespan",purchase_req)[0]==200
assert client.route("api/lifespan",purchase_req)[0]==409
code, stored=client.route("api/lifespan",dict(id=manual,offset=480,archived=True))
note=dict(id=manual,alias="Fixture origin",note="refund received",version=None)
assert client.route("api/archive-note",dict(note,id="never-seen"))[0]==409
assert client.route("api/archive-note",note)[0]==200
assert client.route("api/archive-note",note)[0]==409
updated=client.route("api/lifespan",dict(id=manual,archived=True,offset=480))[1]
assert updated["alias"]=="Fixture origin" and updated["note"]=="refund received"
assert updated["purchase"]==stored["purchase"] and updated["version"]==stored["version"]
assert code==200 and stored["loss"]==40 and stored["periods"]==[-25,-25,35], stored
code, all_ids=client.route("api/snapshot",{})
code, combined=client.route("api/economics",dict(ids=[r["id"] for r in all_ids["rows"]],estimate=True))
assert code==200 and combined["retiredCost"]==-25 and not combined["retiredGap"]
assert client.route("api/economics",dict(ids=ids,estimate=True,**scope))[1]["retiredCount"]==0
replacement=dict(start=today-10,last=today-9,days=20,offset=480,price=0,replaces=manual)
child=dict(purchase_req,id="manual-"+"b"*32,purchase=replacement)
assert client.route("api/lifespan",child)[0]==200
assert client.route("api/lifespan",dict(child,id="manual-"+"c"*32))[0]==409
print("PASS archived snapshot, late refund, replacement, isolated scope and full-pool costs")
print('PASS daily storage, conflict, clear, traffic overview and 30-day single-model quota trend')

code, scenario=client.route('api/economics',{'ids':ids,'current':True})
assert code==200 and scenario['current'] and not scenario['estimatedBefore']
assert client.route('api/rates',{})[1]==saved and ledger() == (before[0], before[1]+2)
print('PASS current-config simulation keeps saved history unchanged')
