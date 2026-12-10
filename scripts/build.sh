#!/usr/bin/env bash
# Nocta を、画面のビルドから起動できる形(bundle/Nocta.app)まで、まとめて作る(Mac)
# 使い方: ./scripts/build.sh [--release] [--run]
#   --release を付けると、普段使いのリリース版を bundle/release/Nocta.app に作る
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
run=false
release=false
app="$root/bundle/Nocta.app"
for arg in "$@"; do
    case "$arg" in
        --run) run=true ;;
        --release) release=true; app="$root/bundle/release/Nocta.app" ;;
        *) echo "知らない引数です: $arg" >&2; exit 1 ;;
    esac
done

# CEFのビルドに、cmake と ninja が要る(Homebrewで入れる: brew install cmake ninja)
for tool in cmake ninja; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "$tool が見つかりません。brew install $tool で入れてください" >&2
        exit 1
    fi
done

# 1. 画面(ui/)をビルドする。裏側は ui/dist を埋め込む
cd "$root/ui"
if [ ! -d node_modules ]; then
    npm install --no-fund --no-audit
fi
npm run build

# 2. 裏側(本体と補助)をビルドし、CEFの本体と一緒に Nocta.app へまとめる
cd "$root"
if [ "$release" = true ]; then
    cargo run -p bundle -- --release
else
    cargo run -p bundle
fi

# 3. 起動する
if [ "$run" = true ]; then
    open "$app"
fi
