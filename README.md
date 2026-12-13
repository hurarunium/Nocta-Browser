# Nocta

自分用の普段使いのブラウザ。エンジンはChromium(CEF、[cef-rs](https://github.com/tauri-apps/cef-rs))、画面はHTML/TypeScript、裏側はRust。

## 構成

| 場所 | 中身 |
|---|---|
| `app/` | 裏側(Rust)。窓・ブラウザの管理、状態の正本、画面とのやり取り |
| `ui/` | 画面。Vite + TypeScript。上の帯(`top.html`)・左の帯(`side.html`)・画面(`screen.html`: 設定など)・メニュー(`menu.html`: 別の小さな窓)。それぞれ別の画面用のブラウザで、窓の中に重ねずに並べる。ビルドした `ui/dist` を裏側に埋め込む。`mockup.html` はクリックできる完成図(本物のビルドには入らない) |
| `tools/bundle/` | CEFの本体と一緒に、起動できる形(`bundle/`)へまとめる道具 |
| `tools/icon/` | アイコンの絵から、WindowsとMacのアイコンを作る道具 |
| `scripts/` | ビルドの手順 |

## ビルドと起動(Windows)

要るもの: Rust、Node.js、Visual Studio Build Tools(C++ と「C++ CMake tools」。cmake と ninja をそこから使う)

```powershell
.\scripts\build.ps1 -Run
```

- 初回は、CEFの本体(数百MB)を取得するので時間がかかる。
- Windowsではサンドボックスを有効にしており、`bundle/Nocta.exe`(CEFの bootstrap.exe)が `nocta.dll` を読み込んで起動する。`cargo run -p nocta` では起動できない。
- `-Release` を付けると、普段使いのリリース版を `bundle/release/Nocta.exe` に作る。`-Destination <フォルダ>` も付けると、できたものをそのフォルダへ写す。
- リリース版は、依存のライセンスの一覧を作るため [cargo-about](https://github.com/EmbarkStudios/cargo-about) が要る(`cargo install cargo-about --locked --features cli`)。

## ビルドと起動(Mac)

要るもの: Rust、Node.js、Xcode Command Line Tools、cmake・ninja(`brew install cmake ninja`)

```bash
./scripts/build.sh --run
```

- `bundle/Nocta.app` にまとめる。中には、補助のプロセス(`app/src/bin/nocta_helper.rs`)を、CEFの決まりどおり `nocta Helper*.app` として5つ入れる。
- `--release` を付けると、普段使いのリリース版を `bundle/release/Nocta.app` に作る。環境変数 `NOCTA_SIGN_IDENTITY` に証明書の名前を入れると、その証明書で署名する(無ければ仮の署名)。
- リリース版は、Windowsと同じく cargo-about が要る。
- Macでは、CEFに触る前に NSApplication を CEF向けのクラスで作る必要がある(`app/src/shared/mac.rs`)。

## データ

プロフィールのデータ(Cookieなど)は、Windowsは `%APPDATA%\Nocta\`、Macは `~/Library/Application Support/Nocta/` に置き、リポジトリには入れない。

## ライセンス

Nocta は [MIT License](LICENSE) で公開する。

リリース版には、次のライセンスの表示を添える。

- `LICENSE.txt`: Nocta 自身のライセンス
- `THIRD-PARTY-LICENSES.html`: Rust の依存のライセンス(`about.toml`・`about.hbs` から cargo-about で作る)
- `CREDITS.html`: Chromium と CEF のライセンス(CEF に同梱)
