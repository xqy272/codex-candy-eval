"""Same-instance comparison on disposable CPR only."""
import json
import sys
import time
import uuid
from native_client import Client, ROOT, WORK

c = Client()
assert c.control.get("pool_quota_fixture")
state = json.loads((WORK / "state.json").read_text())
before = WORK / "before148.json"
stage = sys.argv[1]


def route(path, body=None):
    status, value = c.route("api/" + path, body)
    assert status == 200, (path, status, value)
    return value


def instance():
    return next(i for i in c.api("/api/admin/plugins/instances") if i["id"] == state["instanceId"])


def wait(check):
    for _ in range(360):
        if check():
            return
        time.sleep(.35)
    raise TimeoutError(stage)


def ledger():
    return json.loads((WORK / "upstream-observations.json").read_text())["models"]


def observe():
    data = {p: route(p) for p in ("workspace", "history", "tasks", "batches")}
    ids = state.get("modelUpdateRecords", [])
    data["tasksById"] = [route("task", {"id": i})["record"] for i in ids]
    data["samples"] = [route("sample", {"id": r["id"], "key": r["attempts"][0]["key"]})
                       for r in data["tasksById"]]
    pool = route("pool/overview", {})
    rotation = pool["rotation"]["record"]
    data["rotation"] = {k: rotation[k] for k in ("settings", "group", "members")}
    if rotation["group"]:
        key = next(k for k in pool["scopes"] if k["name"] == "Isolated rotation exercise")
        scoped = route("pool/overview", {"clientKeyId": key["id"]})
        assert sorted(a["id"] for a in scoped["accounts"]) == sorted(rotation["members"])
        data["boundKey"] = key["id"]
    data["ledger"] = ledger()
    data["id"] = instance()["id"]
    return data


if stage == "interrupt" or stage == "cancel":
    task = uuid.uuid4().hex
    route("submit", {"id": task, "accountId": state["accounts"][0]["account_id"],
          "clientKeyId": state["clientKeyId"], "kind": "candy", "profile": "simple-v1",
          "model": "eval-slow", "effort": "", "step": 0})
    wait(lambda: "eval-slow" in ledger())
    if stage == "interrupt":
        item = instance()
        c.api("/api/admin/plugins/instances/update", {"id": item["id"], "instance": {
            **{k: item[k] for k in ("artifactSha256", "configuration", "bindings")},
            "enabled": True, "expectedRevision": item["revision"], "name": "Isolated upgrade"}})
    else:
        route("stop", {"id": task})
    wait(lambda: route("task", {"id": task})["record"]["status"] in ("paused", "stopped"))
    record = route("task", {"id": task})["record"]
    print(record["status"], record["reason"])
    assert ledger().count("eval-slow") == 1
    assert record["status"] == ("paused" if stage == "interrupt" else "stopped")
elif stage in ("paused", "enabled", "empty"):
    if stage == "enabled":
        r = route("pool/overview", {})["rotation"]["record"]
        route("pool/rotation", {"expectedRevision": r["revision"], "settings": {**r["settings"], "enabled": True}})
    wait(lambda: "eval-candy" in ledger())
    snapshot = observe()
    settings = snapshot["rotation"]["settings"]
    assert (settings is None if stage == "empty" else settings["enabled"] == (stage == "enabled"))
    before.write_text(json.dumps(snapshot))
    print("Saved", stage, len(snapshot["ledger"]), "controlled calls")
elif stage in ("switch", "check"):
    if stage == "switch":
        item = instance()
        print("Before switch", item["running"], bool(item["loadError"]), flush=True)
        _, digest = c.install(next((ROOT / "dist").glob("*eval-1.4.8*gz")))
        c.api("/api/admin/plugins/instances/switch-version", {"id": item["id"], "target": {
            "artifactSha256": digest, "expectedRevision": item["revision"]}})
        assert instance()["artifactSha256"] == digest
    expected = json.loads(before.read_text())
    observed = observe()
    assert expected == observed, [k for k in expected if expected[k] != observed.get(k)]
    print("PASS unchanged state, scope, ledger", len(observed["ledger"]), instance()["artifactSha256"])
else:
    raise ValueError(stage)
