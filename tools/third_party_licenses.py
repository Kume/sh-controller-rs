#!/usr/bin/env python3
"""配布物（UF2 / WASM）に添えるライセンス表示を作る。リポジトリのルートで実行する。

使い方:
    python3 tools/third_party_licenses.py <crate> <target> <出力フォルダ> [--extra <名前> <ファイル>]...

配布物に入る crate を `cargo tree` で調べ、各 crate に同梱されたライセンス文を集める。
テストやビルド時だけに使う crate と、手続きマクロ（コンパイル中に PC 上で動くだけ）は含めない。

ライセンス文が同梱されていない crate は次のように補う。どれにも当てはまらなければエラーにする
（表示が漏れたまま配布しないため）。
- tools/licenses/<crate 名>.txt があれば、それを使う
- 「MIT OR Apache-2.0」のように Apache-2.0 を選べる crate は、Apache-2.0 を選んでその全文を載せる
"""
import argparse
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUPPLEMENTS = ROOT / "tools" / "licenses"
LICENSE_FILE = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense)", re.IGNORECASE)


def run(*args: str) -> str:
    return subprocess.run(args, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8").replace("\r\n", "\n").strip("\n")


def can_choose_apache(expression: str) -> bool:
    if "AND" in expression or "(" in expression:
        return False
    return "Apache-2.0" in re.split(r"\s+OR\s+|\s*/\s*", expression)


def license_texts(package: dict) -> list[str]:
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
    if files:
        return [read(f) for f in files]
    supplement = SUPPLEMENTS / f"{package['name']}.txt"
    if supplement.exists():
        return [read(supplement)]
    if can_choose_apache(package["license"] or ""):
        return [read(SUPPLEMENTS / "Apache-2.0.txt")]
    return []


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("crate")
    parser.add_argument("target")
    parser.add_argument("out", type=Path)
    parser.add_argument("--extra", nargs=2, action="append", default=[], metavar=("NAME", "FILE"))
    args = parser.parse_args()

    metadata = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))
    own = set(metadata["workspace_members"])
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    tree = run("cargo", "tree", "--locked", "-p", args.crate, "--target", args.target,
               "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}")
    used = sorted({tuple(line.split()[:2]) for line in tree.splitlines() if line})

    # 同じ文面は 1 回だけ載せる: 文面 → それを使うライブラリ
    summary: list[str] = []
    texts: dict[str, list[str]] = {}
    missing: list[str] = []
    for name, version in used:
        package = packages[(name, version.removeprefix("v"))]
        if package["id"] in own:
            continue
        label = f"{name} {version}"
        found = license_texts(package)
        if not found:
            missing.append(f"{label} ({package['license']}) {package['repository']}")
        summary.append(f"- {label}: {package['license'] or 'see the license text below'}")
        for text in found:
            texts.setdefault(text, []).append(label)
    for name, file in args.extra:
        summary.append(f"- {name}: see the license text below")
        texts.setdefault(read(Path(file)), []).append(name)
    if missing:
        sys.exit("ライセンス文が見つからない crate があります。tools/licenses/<crate 名>.txt を足してください:\n  "
                 + "\n  ".join(missing))

    rule = "=" * 80
    parts = [f"Third-party software included in {args.crate}\n\n" + "\n".join(summary)
             + "\n\nThe Rust standard library is also included. See RUST-STD-COPYRIGHT.html."]
    parts += [f"{rule}\n" + "\n".join(labels) + f"\n{rule}\n\n{text}" for text, labels in texts.items()]

    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "THIRD-PARTY-LICENSES.txt").write_text("\n\n".join(parts) + "\n", encoding="utf-8")
    shutil.copyfile(ROOT / "LICENSE", args.out / "LICENSE")
    sysroot = Path(run("rustc", "--print", "sysroot").strip())
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", args.out / "RUST-STD-COPYRIGHT.html")
    print(f"{args.out}: {len(summary)} libraries, {len(texts)} license texts")


if __name__ == "__main__":
    main()
