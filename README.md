<p align="center">
  <img src="ui/src/assets/nocta.svg" width="96" height="96" alt="Noctaのアイコン">
</p>

<h1 align="center">Nocta</h1>

---

Noctaは趣味と興味で作成をしている個人の作品です。ページの表示にはChromium([CEF](https://bitbucket.org/chromiumembedded/cef)、[cef-rs](https://github.com/tauri-apps/cef-rs))を使い、タブ・画面・機能など外側を自作しています。
裏側はRust、画面はHTMLとTypeScriptで書いています。

## 注意

- 作者が自分で使うために作ったものです。私の作ったものが気になるなど、使うときは、自己責任で使ってください。
- Chromiumの更新に合わせた土台の更新は、手が空いたときに行います。最新のChromiumのセキュリティの修正が入るまでに、時間がかかることがあります。

## 使い方

### ダウンロード

WindowsとMac、2つのOSでリリース版を出しています。
[Releases](https://github.com/hurarunium/Nocta-Browser/releases)から、OSに合うzipをダウンロードして展開します。

#### Windows

展開したフォルダの`Nocta.exe`を起動します。

- 64ビット(x64)のWindows 10以降が必要です
- 署名していないので、初めて起動するときにWindows SmartScreenの警告が出ることがあります。「詳細情報」→「実行」で起動できます

#### Mac

展開した`Nocta.app`を「アプリケーション」フォルダに移して起動します。

- Appleシリコン(M1以降)のMacで、macOS 11以降が必要です。IntelのMacでは動きません
- 作者の自己署名の証明書で署名しているため、ほかのMacではセキュリティーに止められます。「システム設定」→「プライバシーとセキュリティ」で「このまま開く」を押すと起動できます
- 起動したとき、キーチェーンの「Chromium Safe Storage」の使用の許可を求められます。Cookieを暗号化して保存するためのものです。「常に許可」を押すと、次から聞かれません

### キーの操作
Macでは⌘

| キー | すること |
|---|---|
| Ctrl+T | 新しいタブ |
| Ctrl+W | タブを閉じる |
| Ctrl+Shift+T | 閉じたタブを開き直す |
| Ctrl+L | URL欄へ |
| Ctrl+R | 再読み込み |
| Ctrl+Tab / Ctrl+Shift+Tab | 次・前のタブ(MacもCtrl) |
| Ctrl++ / Ctrl+- / Ctrl+0 | 拡大・縮小・元の大きさ |
| F12 | 開発者ツール |
| F11(Macは⌃⌘F) | 全画面 |

### ジェスチャー

最初は次の5つが入っています。設定画面で、ほかの操作に変えられます。
| なぞる向き | すること |
|---|---|
| ↓→ | タブを閉じる |
| ← | 戻る |
| → | 進む |
| ↓ | 新しいタブ |
| ↑↓ | 再読み込み |

### ホームの世界観

プロフィールのフォルダ(下の「データの置き場所」)の中に`home/`を作り、次のファイルを置くと、ホームに出ます。置き換えたものは、次にホームを開いたときに出ます。

- `home/home.json`: 世界の名前・暦の印・日替わりの一言

  ```json
  {
    "name": "世界の名前",
    "era": "暦の印",
    "words": ["一言目", "二言目"]
  }
  ```

- `home/picture.png`(`.jpg`・`.webp`も可): ホームの背景の絵。設定画面から選ぶこともできます

### データの置き場所

タブ・ブックマーク・履歴・Cookieなどは、次のフォルダに置きます。Noctaを消すときは、このフォルダも消してください。

- Windows: `%APPDATA%\Nocta\`
- Mac: `~/Library/Application Support/Nocta/`

パスワードそのものは、このフォルダではなくOS自体の鍵の保管場所にあります。

### Noctaが自分から通信する先

ページを開くときのほかに、Noctaは次へ問い合わせます。

- 広告と追跡の規則: `easylist.to`・`filters.adtidy.org`(起動したときと、24時間ごと)。規則はライセンスの都合で同梱せず、起動したときに取ります
- 土台の新しい版の確認: `crates.io`(起動したときと、24時間ごと)。cef-rsの新しい版が出ると、左の帯に「更新があります」と出ます。これは作者が土台を上げるための知らせで、Noctaの新しい版の知らせではありません
- 検索: URL欄やホームの検索欄に言葉を入れたとき、Googleで検索します

自動の更新はありません。Noctaの新しい版は、Releasesから入れ直してください。

## 開発

ソースからビルドする手順と、リポジトリの構成は[docs/building.md](docs/building.md)にあります。

## ライセンス

Noctaは[MIT License](LICENSE)で公開しています。

リリース版には、次のライセンスの表示を添えています。設定画面の「Noctaについて」からも開けます。

- `LICENSE.txt`: Nocta自身のライセンス
- `THIRD-PARTY-LICENSES.html`: Noctaが使っているRustのライブラリのライセンス(`about.toml`・`about.hbs`からcargo-aboutで作る)
- `CREDITS.html`(`chrome://credits`): ChromiumとCEFのライセンス
