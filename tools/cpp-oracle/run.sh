#!/bin/sh
# C++ 版ファームウェアの SHConfig を使って、Rust 版のテストの期待値を作り直す。
#
#   sh tools/cpp-oracle/run.sh
#
# g++ と git が要る。C++ 版のソースは fuzzilia/sh-controller-xiao を下の固定コミットで取ってくる
# （RP2040 版 fuzzilia/sh-controller-xiao-rp2040 の src/lib も同じ内容）。
# 結果は shared/tests/fixtures/config_expected.txt に書く。CI ではこのスクリプトは動かさず、
# 書き出したファイルと Rust 版の出力を比べるだけ。
set -eu

CPP_REPO=https://github.com/fuzzilia/sh-controller-xiao
CPP_COMMIT=1914bd9ed8488224eef25f19db9e6f979368b449

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

git -C "$WORK" init -q src
git -C "$WORK/src" fetch -q --depth 1 "$CPP_REPO" "$CPP_COMMIT"
git -C "$WORK/src" checkout -q FETCH_HEAD
LIB="$WORK/src/main/src/lib"

g++ -std=c++17 -O1 -I "$LIB" -o "$WORK/config_oracle" \
    "$ROOT/tools/cpp-oracle/config_oracle.cpp" "$LIB/SHConfig.cpp"

"$WORK/config_oracle" < "$ROOT/shared/tests/fixtures/config_cases.txt" > "$ROOT/shared/tests/fixtures/config_expected.txt"
echo "wrote shared/tests/fixtures/config_expected.txt"
