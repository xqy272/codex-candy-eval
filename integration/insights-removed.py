"""Run last in the disposable pool fixture. Never target an external gateway."""
import json
from native_client import Client, WORK

client = Client()
assert client.control.get("pool_quota_fixture") and client.control.get("cache_fixture")
assert client.base == "http://127.0.0.1:18380"
client.page_id = "codex-pool-insights"
state = json.loads((WORK / "state.json").read_text())
assert client.extension()["target"]["instanceId"] == state["insightsId"]
account = state["poolAccounts"]["H"]
code, before = client.route("api/snapshot", {})
assert code == 200 and not before["identityWarning"]
assert [row["name"] for row in before["rows"] if row["id"] == account] == ["Pool H"]
code, live = client.route("api/lifespan", dict(id=account, offset=480, summary=True))
assert code == 200 and live["success"] > 0 and live["purchase"] is None
client.api("/api/admin/accounts/delete", {"provider":"openai","accountIds":[account]})
code, after = client.route("api/snapshot", {})
assert code == 200 and all(r["id"] != account for r in after["rows"])
code, book = client.route("api/purchases", dict(offset=480, exclude=[r["id"] for r in after["rows"]]))
old = next(r for r in book["rows"] if r["id"] == account)
assert old["identity"]["label"] == "Pool H" and old["formerPrice"]["days"] == 30
assert old["input"] == live["input"] and old["success"] == live["success"]
assert client.route("api/archive-note", dict(id=account,alias="After removal",note="Test",version=None))[0] == 200
code, old = client.route("api/lifespan",dict(archived=True,id=account,offset=480))
assert code==200 and old["alias"]=="After removal" and old["purchase"] is None
print("PASS removed local fixture retains identity, former price and usage, rename without purchase")
