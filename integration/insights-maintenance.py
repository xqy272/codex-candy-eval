"""Run after insights-browser.mjs with no iframe open, on the isolated host only."""
import json
import time
from native_client import Client, WORK

client = Client()
assert client.control.get("pool_quota_fixture") and client.control.get("cache_fixture")
client.page_id = "codex-pool-insights"


def ledger():
    data = json.loads((WORK / "upstream-observations.json").read_text())
    return len(data["models"]), len(data["quota_reads"])


before = ledger()
code, policy = client.route("api/maintenance", {})
assert code == 200 and policy["enabled"] is False
code, enabled = client.route("api/maintenance", {"enabled": True, "version": policy["version"]})
assert code == 200 and enabled["enabled"]
code, disabled = client.route("api/maintenance", {"enabled": False, "version": enabled["version"]})
assert code == 200 and not disabled["enabled"]
assert client.route("api/maintenance", {"enabled": True, "version": enabled["version"]})[0] == 409
code, first = client.route("api/snapshot", {})
assert code == 200 and not first.get("cached")
ids = sorted(row["id"] for row in first["rows"])
assert client.route("api/history", {"ids": ids, "end": first["end"]})[0] == 200
assert client.route("api/economics", dict(ids=ids, end=first["end"], days=1, window="summary", estimate=True))[0] == 200
print("Waiting for CPR maintenance with no iframe or foreground polling", flush=True)
time.sleep(185)
for _ in range(10):
    code, second = client.route("api/snapshot", {"preferCache": True})
    assert code == 200 and second.get("cached")
    if second["end"] > first["end"]:
        break
    time.sleep(8)
assert second["end"] - first["end"] >= 180000
assert sorted(row["id"] for row in second["rows"]) == ids
assert ledger() == before
print("PASS maintenance advanced the cached snapshot without an iframe or extra upstream requests",
      (second["end"] - first["end"]) // 1000, "seconds", before)
