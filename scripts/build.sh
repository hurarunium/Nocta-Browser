#!/usr/bin/env bash
# ブラウザを、画面のビルドから起動できる形(bundle/browser.app)まで、まとめて作る(Mac)
# 使い方: ./scripts/build.sh [--run]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
run=false
for arg in "$@"; do
    case "$arg" in
        --run) run=true ;;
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

# 2. 裏側(本体と補助)をビルドし、CEFの本体と一緒に bundle/browser.app へまとめる。
#    cef-rs の build_bundle は、デバッグ版だけをまとめる
cd "$root"
cargo run -p bundle

# 3. 起動する
if [ "$run" = true ]; then
    open "$root/bundle/browser.app"
fi
