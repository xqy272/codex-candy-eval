"""Validate all current plugins and assemble one CPR-compatible stable release."""
from pathlib import Path
import hashlib
import json
import shutil
import tarfile
from check_package import check

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
TARGET = "x86_64-unknown-linux-gnu"


def main():
    assets = []
    sums = []
    for project in (ROOT, ROOT / "plugins/pool-insights", ROOT / "plugins/astra-router"):
        manifest = json.loads((project / "plugin.json").read_text(encoding="utf-8"))
        name = f"{manifest['publisher']}.{manifest['name']}-{manifest['version']}-{TARGET}.tar.gz"
        archive = DIST / name
        result = check(archive)
        with tarfile.open(archive, "r:gz") as package:
            actual = json.loads(package.extractfile("plugin.json").read())
        if (
            result["protocol"] != 9
            or any(actual.get(k) != manifest[k] for k in ("publisher", "name", "version", "engines"))
            or result["target"] != {"os": "linux", "architecture": "x86_64"}
        ):
            raise ValueError(f"Release metadata mismatch: {name}")
        assets.extend([archive, DIST / (name + ".sha256")])
        sums.append(f"{result['sha256']}  {name}\n")
    # Identify an immutable set, so an old package can never leak into a new upload.
    checksums = "".join(sums).encode()
    folder = DIST / ("release-" + hashlib.sha256(checksums).hexdigest()[:16])
    folder.mkdir(exist_ok=True)
    if set(p.name for p in folder.iterdir()) - {a.name for a in assets} - {"checksums.txt"}:
        raise ValueError("Unexpected release assets")
    for asset in assets:
        shutil.copyfile(asset, folder / asset.name)
    (folder / "checksums.txt").write_bytes(checksums)
    print(folder)


if __name__ == "__main__":
    main()
