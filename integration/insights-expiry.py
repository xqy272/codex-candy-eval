"""Only with a fresh local CPR 3.70.0 pool fixture. Never use production accounts."""

import base64
import json
import time
from native_client import Client, ROOT

c = Client()
assert c.control.get("pool_quota_fixture") and not c.api("/api/admin/accounts")["items"]
c.page_id = "codex-pool-insights"


def credential(alias, plan):
    def b64(value):
        return base64.urlsafe_b64encode(json.dumps(value).encode()).decode().rstrip("=")

    claims = {
        "exp": int(time.time()) + 5 * 86400,
        "email": f"pool-{alias.lower()}@example.invalid",
        "https://api.openai.com/auth": {
            "chatgpt_plan_type": plan,
            "chatgpt_account_id": f"isolated-pool-{alias}",
            "chatgpt_user_id": f"isolated-user-{alias}",
        },
    }
    return ".".join(
        [b64({"alg": "RS256"}), b64(claims), f"unverified-fixture-pool-{alias.lower()}"]
    )


def put(plan):
    return c.api(
        "/api/admin/accounts/import",
        {
            "provider": "openai",
            "data": {"name": "Expiry fixture", "accessToken": credential("X", plan)},
        },
    )["accountIds"][0]


acct = put("plus")


def install(ver):
    return c.install(
        ROOT
        / f"dist/cloudops.codex-pool-insights-{ver}-x86_64-unknown-linux-gnu.tar.gz"
    )[1]


old = install("1.4.49")
inst = c.extension()["target"]["instanceId"]


def snap():
    code, report = c.route("api/snapshot", {})
    assert code == 200
    return report["rows"][0]["profile"]["plan"]


assert snap() == "plus"
print("PASS old account")
today = int(time.time() / 86400)
req = dict(id=acct, offset=0)
entry = dict(
    start=today - 28,
    price=60,
    offset=0,
    charges=[dict(kind="refund", day=today, amount=10)],
)
code, res = c.route("api/lifespan", dict(req, purchase=entry))
assert code == 200
version = res["saved"]
version_name = json.loads((ROOT / "plugins/pool-insights/plugin.json").read_text())[
    "version"
]
new = install(version_name)


def switch(sha):
    path = "/api/admin/plugins/instances"
    item = next(i for i in c.api(path) if i["id"] == inst)
    c.api(
        path + "/switch-version",
        dict(
            id=inst, target=dict(artifactSha256=sha, expectedRevision=item["revision"])
        ),
    )
    assert c.extension()["target"]["artifactSha256"] == sha


switch(new)
assert c.route("api/lifespan", req)[1]["purchase"]["price"] == 60
print("PASS 1.4.49 paid registration retained")
close = dict(req, archived=True, expireFree=today - 1, version=version)
assert c.route("api/lifespan", close)[0] == 409
assert acct == put("free")
print("plan", snap())
assert snap() == "free"
assert c.route("api/lifespan", dict(close, version=version + 1))[0] == 409
code, row = c.route("api/lifespan", close)
assert (
    code == 200
    and row["purchase"]["reason"] == "expired"
    and row["purchase"]["charges"][0]["amount"] == 10
)
assert c.route("api/lifespan", close)[0] == 409
print("PASS Free expiration, late refund, paid/stale/duplicate rejection")
c.api("/api/admin/accounts/delete", {"provider": "openai", "accountIds": [acct]})
switch(old)
assert (
    c.route("api/lifespan", dict(req, archived=True))[1]["purchase"]["reason"]
    == "expired"
)
switch(new)
assert (
    c.route("api/lifespan", dict(req, archived=True))[1]["purchase"]["charges"][0][
        "amount"
    ]
    == 10
)
print("PASS delete, rollback and re-upgrade")
