"""Run last in the disposable pool fixture. Never target an external gateway."""
import json
import time
import urllib.request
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

# Pool H has no purchase. Link it to F without creating a zero-price original.
today = old["today"]
child = state["poolAccounts"]["F"]
replacement = dict(start=today, days=30, price=0, offset=480, replaces=account)
end = dict(id=account, version=None, last=today, reason="early", offset=480)
link = dict(id=child, offset=480, version=None, purchase=replacement, origin=end)
for bad in (dict(link,version=11), dict(link,origin=dict(end,version=99)),
            dict(link,origin=dict(end,reason="expired")),dict(link,origin=dict(end,last=today+1)),
            dict(link,origin=dict(end,id=child)),dict(link,purchase=dict(replacement,start=today-1))):
    assert client.route("api/lifespan",bad)[0] == 409
assert client.route("api/lifespan",dict(id=account,archived=True,offset=480))[1]["version"] is None
code, saved = client.route("api/lifespan",link)
assert code==200 and saved["saved"] and saved["closedVersion"]
parent=saved["origin"]
assert parent["closure"]["reason"]=="early" and parent["closure"]["last"]==today
assert parent["purchase"] is None and parent["formerPrice"]==old["formerPrice"]
assert parent["alias"]=="After removal"
assert client.route("api/lifespan",link)[0]==409
code, fresh=client.route("api/lifespan",dict(id=child,offset=480,summary=True))
assert code==200 and fresh["purchase"]["replaces"]==account and fresh["purchase"]["price"]==0
duplicate=dict(id="manual-"+"e"*32,archived=True,offset=480,purchase=replacement)
assert client.route("api/lifespan",duplicate)[0]==409
assert client.route("api/lifespan",dict(duplicate,origin=end))[0]==409
assert client.route("api/lifespan",dict(id=child,offset=480,version=saved["saved"],purchase=dict(replacement,price=5)))[0]==200
# The lifetime projection, automatic economics and local daily calendar share a cutoff.
ids=[r["id"] for r in after["rows"]]
code, report=client.route("api/economics", dict(ids=ids,days=7,estimate=True,offset=480))
assert code==200 and not report["partial"] and not report["retiredGap"], (code,report.get("gaps"))
assert "estimatedNet" in report["calendar"][0]
for gap in report["gaps"]:
    if gap["suffix"]==account[-6:]:
        assert gap["linked"] and not gap["missing"] and gap["shared"], gap
assert len(report["calendar"])==7 and report["calendar"][0]["day"]==today
assert "schedule" in parent and parent["schedule"]["loss"]>0
day=86400000
start=parent["schedule"]["start"]
stop=parent["schedule"]["end"]
rate=parent["formerPrice"]["price"]/parent["formerPrice"]["days"]
days=(min(stop,report["end"])-max(start,report["start"]))/day
# Includes the fixture's separate 25 yuan late refund. H and its replacement
# belong to one purchase. Only the difference is added.
expected=days*(rate+1/3)+parent["schedule"]["loss"]-25
assert abs(report["retiredCost"]-expected)<1e-5,(report["retiredCost"],expected)
assert abs(report["calendar"][0]["adjustment"]-(parent["schedule"]["loss"]-25))<1e-6
assert account not in json.dumps(report)
print("PASS closure-only historical price, one late refund, same cutoff and seven local days")

# Explicit opt-in for a normally expired account. Unrelated edits preserve existing links.
expired="manual-"+"f"*32
paid=dict(price=30,start=today-32,last=today-2,reason="expired",offset=480)
assert client.route("api/lifespan",dict(id=expired,archived=True,offset=480,purchase=paid))[0]==200
exception=dict(duplicate,purchase=dict(replacement,replaces=expired))
assert client.route("api/lifespan",exception)[0]==409
code, linked=client.route("api/lifespan",dict(exception,allowExpired=True))
assert code==200
assert client.route("api/lifespan",dict(exception,version=linked["saved"]))[0]==200
print("PASS single-submit closure on unregistered removed account, free and paid replacement, duplicate and stale rejection, expiry opt-in")

# A linked archived parent without a usage snapshot needs no purchase edits.
code, history=client.route("api/economics", dict(ids=ids,days=7,estimate=True,offset=480))
assert code==200 and not history["partial"] and history["retiredRevenueGap"]
gap=next(g for g in history["gaps"] if g["suffix"]==expired[-6:])
assert gap["linked"] and not gap["missing"] and gap["shared"], gap
assert expired not in json.dumps(history)
assert history["calendar"][-1]["estimatedNet"] is not None
assert history["calendar"][-1]["net"] is None
assert history["calendar"][1]["estimatedNet"] is None
print("PASS linked purchase retained, incomplete subsidy days isolated without exposing origin ID")

# No historical request may be relabelled by a newly saved source rule.
code, initial = client.route("api/sites", {"hours": 24})
assert code == 200 and initial["version"] is None and not initial["rules"]
rules = [dict(id=child, site="Fixture", group=False, paid=False)]
assert client.route("api/sites", dict(rules=rules, version=None))[0] == 200
assert client.route("api/sites", dict(rules=rules, version=None))[0] == 409
code, sites = client.route("api/sites", {"hours": 168})
assert code == 200 and sites["rules"] == rules
assert next(r for r in sites["rows"] if r["site"] == "Fixture")["stats"]["success"] == 0
assert client.route("api/sites", dict(version=sites["version"],rules=rules*2))[0] == 409
assert client.route("api/lifespan",dict(id=account,archived=True,offset=480,expireFree=today))[0]==409
print("PASS sites, no retroactive assignment, conflict, duplicate and invalid Free closure rejected")

# Produce one counted request only against run_host.py's isolated upstream.
group = client.api('/api/admin/account-groups/create', {'name':'Site test','color':'#314DBFFF'})['id']
client.api('/api/admin/accounts/batch-update', {'accountIds':[child],'groupIds':[group]})
key = client.api('/api/admin/client-keys/create', {'name':'Site fixture','groupIds':[group],
    'maxConcurrency':1,'requestsPerMinute':0})['plaintextKey']
rule = dict(id=group, group=True, site="Local", paid=False)
assert client.route("api/sites",dict(rules=[rule],version=sites["version"]))[0]==200
request = urllib.request.Request(client.base + '/v1/responses',
    headers={'Authorization': 'Bearer ' + key, 'Content-Type': 'application/json'},
    data=json.dumps(dict(model="eval-pool",input="site fixture",stream=False,store=False)).encode())
with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request,timeout=25) as response:
    assert json.load(response)['status']=='completed'
for _ in range(30):
    time.sleep(.3)
    code, report=client.route('api/sites',dict(hours=1))
    assert code==200
    match=next(r for r in report["rows"] if r["site"]=="Local")
    if match["stats"]["success"]==1:
        break
assert match["stats"]["success"]==1 and match["stats"]["tokens"]>0, match
assert any(d["id"]==child and d["site"]=="Local" for d in report["details"])
print("PASS actual counted site request, routing group, model detail and tokens")
