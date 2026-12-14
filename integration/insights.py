"""CPR 3.65.0 loopback fixtures only. Never log account or key identifiers."""
import hashlib
import json
import sys
import time
from native_client import Client, WORK, ROOT

client = Client()
assert client.control.get("pool_quota_fixture")
client.page_id = "codex-pool-insights"
state_path = WORK / "state.json"
stage = sys.argv[1]
state = {} if stage == "alone" else json.loads(state_path.read_text())


def route(path, body=None):
    code, value = client.route("api/" + path, body or {})
    assert code == 200, (code, path, value.get("error"))
    return value


def ledger():
    time.sleep(1.3)
    value = json.loads((WORK / "upstream-observations.json").read_text())
    return len(value["models"]), len(value["quota_reads"])


def toggle(instance_id, enable):
    prefix = "/api/admin/plugins/instances/"
    if not enable:
        client.api(prefix + "disable", {"id": instance_id})
        return
    item = next(i for i in client.api(prefix[:-1]) if i["id"] == instance_id)
    client.api(prefix + "update", {"id": instance_id, "instance": {
        **{k: item[k] for k in ("name", "artifactSha256", "configuration", "bindings")},
        "enabled": True, "expectedRevision": item["revision"]}})


if stage in ("install", "alone"):
    archive = next((ROOT / "dist").glob("*insights-1.4.8*gz"))
    installed, digest = client.install(archive)
    if "insightsId" in state:
        item = next(i for i in client.api("/api/admin/plugins/instances") if i["id"] == state["insightsId"])
        if item["artifactSha256"] != digest:
            client.api("/api/admin/plugins/instances/switch-version", {"id": item["id"], "target": {
                "artifactSha256": digest, "expectedRevision": item["revision"]}})
    else:
        state["insightsId"] = installed["defaultInstanceId"]
    state["insightsDigest"] = digest
    state_path.write_text(json.dumps(state))
    print("installed", digest, flush=True)
    assert route("snapshot")["instance"] == state["insightsId"]
    if stage == "alone":
        assert not route("snapshot")["rows"] and not route("usage")["unique"]
        assert ledger() == (0, 0)
        print("PASS analysis alone")
elif stage == "identify":
    state["insightsId"] = client.extension()["target"]["instanceId"]
    state["insightsDigest"] = client.extension()["target"]["artifactSha256"]
    assert state["insightsId"] != state["instanceId"]
    assert not client.api("/api/admin/plugins/instances")[0]["loadError"]
    state_path.write_text(json.dumps(state))
elif stage == "coexist":
    before = ledger()
    for target, other in [(state["instanceId"], "codex-pool-insights"), (state["insightsId"], "codex-candy-eval")]:
        toggle(target, False)
        client.page_id = other
        assert client.route("api/snapshot", {} if other == "codex-pool-insights" else None)[0] == 200
        toggle(target, True)
    assert ledger() == before
    print("PASS disabling each instance kept the other available")
elif stage in ("check", "refresh"):
    before = ledger()
    archive = next((ROOT / "dist").glob("*insights-1.4.8*gz"))
    assert client.extension()["target"]["artifactSha256"] == state["insightsDigest"] == hashlib.sha256(archive.read_bytes()).hexdigest()
    scope = {"clientKeyId": state["poolSourceId"]}
    ids = list(state["poolAccounts"].values())
    snap = route("snapshot", scope)
    assert {r["id"] for r in snap["rows"]} == set(ids)
    assert all(r["quota"] and len(r["quota"]["windows"]) == 2 for r in snap["rows"])
    data = route("history", {**scope, "ids": ids, "end": snap["end"]})
    print("history evidence", [(r["week"]["latest"] is not None, r["short"]["latest"] is not None)
                               for r in data["rows"]], flush=True)
    assert all(r["week"]["latest"] and r["short"]["latest"] for r in data["rows"])
    for payload in [{}, scope]:
        usage = route("usage", payload)
        print("scope" if payload else "all", usage["unique"], usage["total"], usage["nativeRequests"], flush=True)
        assert not usage["partial"] and usage["total"]["counted"] >= 3
        if not client.control.get("cache_fixture"):
            assert usage["total"]["input"] == 20 * usage["total"]["comparable"]
            assert usage["total"]["cached"] == 0
        elif payload:
            totals = usage["total"]
            # 3.65.0 reports a known zero for the third fixture's omitted breakdown.
            # True nulls at the SDK boundary are tested separately in usage.rs.
            assert totals["input"] == 400020 and totals["cached"] == 215000
            assert totals["unknown"] == 0 and totals["comparable"] == 3
            large = [g["counts"] for g in usage["groups"] if g["size"] == 3]
            assert sum(g["input"] for g in large) == 400000
            assert sum(g["cached"] for g in large) == 215000
            assert usage["anomalyCount"] == 1 and usage["anomalies"][0]["input"] == 300000
        if payload:
            assert all(g["key"] == state["poolSourceId"] for g in usage["groups"])
    outside = state["accounts"][0]["account_id"]
    assert client.route("api/history", {**scope, "ids": [outside]})[0] == 409
    assert client.route("api/refresh", {**scope, "accountIds": [outside]})[0] == 409
    assert ledger() == before
    if stage == "refresh":
        fixture_path = WORK / "pool-fixture.json"
        fixture = json.loads(fixture_path.read_text())
        fixture["H"]["fail"] = True
        fixture_path.write_text(json.dumps(fixture))
        results = route("refresh", {**scope, "accountIds": ids})["results"]
        assert results[state["poolAccounts"]["H"]] == "failed" and list(results.values()).count("updated") == 2
        fixture["H"].pop("fail")
        fixture_path.write_text(json.dumps(fixture))
        failed_id = state["poolAccounts"]["H"]
        assert route("refresh", {**scope, "accountIds": [failed_id]})["results"][failed_id] == "updated"
        after = ledger()
        reads = json.loads((WORK / "upstream-observations.json").read_text())["quota_reads"][before[1]:]
        # The host may retry the 503 response within the first explicit refresh.
        assert after[0] == before[0] and set(reads) == {"F", "G", "H"}
        assert reads.count("F") == reads.count("G") == 1 and reads.count("H") >= 2
        assert reads[-1] == "H"
        print("explicit quota fixture calls", len(reads))
    print("PASS independent quota, Key scope, history and usage", ledger())
else:
    raise ValueError(stage)
