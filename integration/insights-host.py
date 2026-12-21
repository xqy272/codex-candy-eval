"""Check the installed pool archive after switching a disposable CPR database."""
import hashlib
import json
import sys

from native_client import Client, ROOT, WORK

client = Client()
assert client.base == "http://127.0.0.1:18380"
assert client.control.get("pool_quota_fixture") and client.control.get("cache_fixture")
assert client.api("/api/admin/system/version")["version"] == sys.argv[1]
client.page_id = "codex-pool-insights"
state = json.loads((WORK / "state.json").read_text())
manifest = json.loads((ROOT / "plugins/pool-insights/plugin.json").read_text())
name = f"cloudops.codex-pool-insights-{manifest['version']}-x86_64-unknown-linux-gnu.tar.gz"
payload = (ROOT / "dist" / name).read_bytes()
digest = hashlib.sha256(payload).hexdigest()
assert digest == state["insightsDigest"]
verified = client.api("/api/admin/plugins/artifacts/upload/verify", payload)
assert verified["metadata"]["sha256"] == digest
target = client.extension()["target"]
assert target["instanceId"] == state["insightsId"] and target["artifactSha256"] == digest
code, snapshot = client.route("api/snapshot", {})
assert code == 200 and len(snapshot["rows"]) == 8
assert client.route("api/views", {})[1]["items"][0]["name"] == "Key fixture"
assert client.route("api/rates", {})[1]["versions"]
ids = [row["id"] for row in snapshot["rows"]]
for span, hours in [({"hours": 5}, 5), ({"days": 1}, 24), ({"days": 7}, 168)]:
    code, report = client.route("api/economics", dict(ids=ids, estimate=True, **span))
    assert code == 200 and not report["partial"] and report["traffic"]["requests"] > 0
    assert report["end"] - report["start"] == hours * 3600000
    assert len(report["plans"]) == 3
    if hours == 24:
        assert report["purchases"][state["poolAccounts"]["G"]]["amount"] == 65
        assert report["retiredCost"] == -25
state["insightsHost"] = sys.argv[1]
(WORK / "state.json").write_text(json.dumps(state))
print("PASS", sys.argv[1], "package, original instance, views, rates, purchase, refund and 5h/24h/7d")
