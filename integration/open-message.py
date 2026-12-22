"""Exercise an old Candy instance across the disposable CPR host matrix."""
import json
import sys
import time
import uuid

from native_client import Client, ROOT, WORK

client = Client()
assert client.control.get("pool_quota_fixture")
state = json.loads((WORK / "state.json").read_text())
stage = sys.argv[1]


def route(path, body=None):
    status, value = client.route("api/" + path, body)
    assert status == 200, (path, status, value)
    return value


def wait(check):
    for _ in range(450):
        if value := check():
            return value
        time.sleep(.3)
    raise TimeoutError(stage)


def run(kind, model, **options):
    req = dict(id=uuid.uuid4().hex, accountIds=[state["accounts"][0]["account_id"]],
               clientKeyId=state["clientKeyId"], model=model, kind=kind, profile="simple-v1",
               repeats=1, concurrency=2, outputVersion="svg-v1", **options)
    batch = route("batch-submit", req)["batch"]
    task = {"id": batch["taskIds"][0]}
    wait(lambda: route("task", task)["record"]["status"] in ("completed", "paused"))
    record = route("task", task)["record"]
    assert record["status"] == "completed", record["reason"]
    return record, route("sample", {**task, "key": record["attempts"][0]["key"]})["sample"]


if stage == "upgrade":
    item = next(i for i in client.api("/api/admin/plugins/instances") if i["id"] == state["instanceId"])
    _, digest = client.install(next((ROOT / "dist").glob("*eval-1.4.42*gz")))
    client.api("/api/admin/plugins/instances/switch-version", {"id": item["id"], "target": {
        "artifactSha256": digest, "expectedRevision": item["revision"]}})

assert state["baselineRecordId"] in json.dumps(route("history"))
wait(lambda: "gpt-6.3-astra" in route("models", {"clientKeyId": state["clientKeyId"]})["models"])
if stage == "test":
    message = "  你好👋\n42  "
    record, sample = run("ciallo", "gpt-6.3-astra", message=message, effort="low")
    assert sample["prompt"] == message and record["verdict"] == "responded"
    record, _ = run("fingerprint", "eval-fp", effort="")
    assert record["validSamples"] == 3
    assert "gpt-6.3-astra" in {r["model"] for r in record["attribution"]["results"]}
    def settled():
        snapshot = json.loads((WORK / "upstream-observations.json").read_text())
        return snapshot if len(snapshot["models"]) >= 7 and not snapshot["active"] else None

    ledger = wait(settled)
    [astra] = [c for c in ledger["timeline"] if c["model"] == "gpt-6.3-astra"]
    assert astra["effort"] == "low"
    assert ledger["models"] == ["eval-candy", "eval-ciallo", "eval-ciallo", "gpt-6.3-astra",
                                "eval-fp", "eval-fp", "eval-fp"], ledger["models"]
    assert all(c["plainCiallo"] for c in ledger["timeline"] if c["model"] == "eval-ciallo")
else:
    record, sample = run("ciallo", "eval-ciallo", effort="")
    assert sample["prompt"] == "ciallo" and record["pluginVersion"] == "1.4.42"
print("PASS", stage, flush=True)
