#!/usr/bin/env bash
# cef クレート(CEF の本体と組)を新しい版に上げて、Nocta をビルドし直す(Mac)
# 使い方: ./scripts/update.sh [版]   版を省くと、crates.io のいちばん新しい安定版にする(例: 158.1.0)
# 自動の入れ替えはしない。終わったら、git diff で Cargo.toml・Cargo.lock の変わりを確かめてからコミットする
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version="${1:-}"
if [ -z "$version" ]; then
    # crates.io は、問い合わせる側の名前(User-Agent)を求める。個人の情報は入れない
    latest="$(curl -fsS -A "Nocta update script" "https://crates.io/api/v1/crates/cef" \
        | sed -n 's/.*"max_stable_version":"\([^"]*\)".*/\1/p')"
    version="${latest%%+*}"
fi
if ! printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
    echo "版の形が違います: '$version'(158.1.0 の形で渡してください)" >&2
    exit 1
fi

current="$(sed -n 's/^cef = { version = "=\([^"]*\)".*/\1/p' Cargo.toml)"
if [ "$current" = "$version" ]; then
    echo "すでに cef $version です"
    exit 0
fi
echo "cef を $current から $version に上げます"

# 1. 版を書き換え、Cargo.lock を合わせる
sed -i '' "s/^cef = { version = \"=$current\"/cef = { version = \"=$version\"/" Cargo.toml
cargo update -p cef --precise "$version"

# 2. ビルドし直す(CEF の本体は、ビルドのときに新しい版が落とされる)
./scripts/build.sh

echo "更新しました(cef $version)。Nocta を起動し直して、ページが開けることを確かめてください"
