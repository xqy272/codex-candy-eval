"""构建自包含 CPR 插件归档，不上传、不安装、不调用模型。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import tempfile
import subprocess
from verify_sources import verify
from check_package import check

ROOT = Path(__file__).resolve().parents[1]
TARGETS = ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "aarch64-apple-darwin")


def run(args, cwd=ROOT):
    subprocess.run([str(v) for v in args], cwd=cwd, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--plugin", choices=["candy", "pool", "astra"], default="candy")
    parser.add_argument("--zig", action="store_true", help="Linux GLIBC 2.28 发行构建")
    parser.add_argument("--package-only", action="store_true", help="使用已验证的前端和目标二进制")
    parser.add_argument("--cli", help="官方 cpr-plugin CLI 的路径")
    args = parser.parse_args()
    cli = shutil.which(args.cli or os.environ.get("PLUGIN_CLI", "cpr-plugin"))
    if not cli:
        parser.error("未找到官方 cpr-plugin CLI，请设置 PLUGIN_CLI；参见 README")
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if not npm and not args.package_only:
        parser.error("需要 Node.js 24+ 和 npm")
    verify()
    project = ROOT / {"pool": "plugins/pool-insights", "astra": "plugins/astra-router", "candy": "."}[args.plugin]
    ui = ROOT / "frontend" / {"pool": "insights", "astra": "astra", "candy": "."}[args.plugin] / "dist"
    manifest = json.loads((project / "plugin.json").read_text(encoding="utf-8"))
    backend = project / "backend"
    binary = backend / "target" / args.target / "release" / manifest["name"].replace("codex-", "cpr-", 1)
    if not args.package_only:
        run([npm, "ci", "--no-audit", "--no-fund"], ROOT / "frontend")
        run([npm, "run", "build" if args.plugin == "candy" else f"build:{args.plugin}"], ROOT / "frontend")
        run(["cargo", "+1.99.1", "zigbuild" if args.zig else "build", "--release", "--locked",
             "--target", args.target + (".2.28" if args.zig else ""), "--target-dir", backend / "target",
             "--manifest-path", backend / "Cargo.toml"])
    resources = {name: ui / name[4:] if name.startswith("web/") else ROOT / name
                 for name in manifest["resources"]}
    with tempfile.TemporaryDirectory() as directory:
        stage = Path(directory)
        shutil.copyfile(project / "plugin.json", stage / "plugin.json")
        for name, source in resources.items():
            (stage / name).parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(source, stage / name)
        run([cli, "package", "--manifest", stage / "plugin.json", "--binary", binary,
             "--target", args.target, "--output-dir", ROOT / "dist"])
    check(ROOT / f"dist/{manifest['publisher']}.{manifest['name']}-{manifest['version']}-{args.target}.tar.gz",
          {**resources, manifest["main"]: binary})


if __name__ == "__main__":
    main()
