"""Opt-in public GitHub check from an isolated CPR, verifies packages without installing them."""
from pathlib import Path
import argparse
import hashlib
import json
from native_client import Client, ROOT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--public-github", action="store_true", required=True)
parser.parse_args()
client = Client()
assert client.control.get("pool_quota_fixture")
repo = "xqy272/codex-candy-eval"
prefix = "/api/admin/plugins/"
for manifest in (Path("plugins/pool-insights/plugin.json"), Path("plugin.json"), Path("plugins/astra-router/plugin.json")):
    spec = json.loads((ROOT / manifest).read_text(encoding="utf-8"))
    plugin = spec["publisher"] + "." + spec["name"]
    asset = f"{plugin}-{spec['version']}-x86_64-unknown-linux-gnu.tar.gz"
    sha = hashlib.sha256((ROOT / "dist" / asset).read_bytes()).hexdigest()
    source = {"kind": "github", "repository": repo}
    client.api(prefix + "update-sources", {"pluginId": plugin, "source": source,
               "policy": {"kind": "stable"}, "outboundProxyId": None})
    release = client.api(prefix + "updates/check", {"pluginId": plugin, "credentialIds": []})["release"]
    assert sum(a["name"] == asset for a in release["assets"]) == 1
    location = {**source, "asset": asset, "tag": release["tag"], "allow_prerelease": False, "sha256": sha}
    verified = client.api(prefix + "artifacts/verify", {"location": location, "credentialIds": [],
                          "outboundProxyId": None, "expectedPluginId": plugin})["metadata"]
    assert verified["sha256"] == sha and verified["version"] == spec["version"]
    print("PASS", release["tag"], asset, sha, flush=True)
