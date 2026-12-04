# browser

自分用の普段使いのブラウザ(名前は未定)。エンジンはChromium(CEF、[cef-rs](https://github.com/tauri-apps/cef-rs))、画面はHTML/TypeScript、裏側はRust。

## 構成

| 場所 | 中身 |
|---|---|
| `app/` | 裏側(Rust)。窓・ブラウザの管理、画面とのやり取り |
| `ui/` | 画面(左の帯)。Vite + TypeScript。ビルドした `ui/dist` を裏側に埋め込む |
| `tools/bundle/` | CEFの本体と一緒に、起動できる形(`bundle/`)へまとめる道具 |
| `scripts/` | ビルドの手順 |

## ビルドと起動(Windows)

要るもの: Rust、Node.js、Visual Studio Build Tools(C++ と「C++ CMake tools」。cmake と ninja をそこから使う)

```powershell
.\scripts\build.ps1 -Run
```

- 初回は、CEFの本体(数百MB)を取得するので時間がかかる。
- Windowsではサンドボックスを有効にしており、`bundle/browser.exe`(CEFの bootstrap.exe)が `browser.dll` を読み込んで起動する。`cargo run -p browser` では起動できない。

## Mac

未対応(Phase 0のMacの作業で、`.app` へのまとめ方と合わせて入れる)。

## データ

プロフィールのデータ(Cookieなど)は、Windowsは `%APPDATA%\browser\`、Macは `~/Library/Application Support/browser/` に置き、リポジトリには入れない。
