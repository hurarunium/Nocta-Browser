# ブラウザを、画面のビルドから起動できる形(bundle/)まで、まとめて作る(Windows)
# 使い方: .\scripts\build.ps1 [-Release] [-Run]
param(
    [switch]$Release,
    [switch]$Run
)

# 失敗は、各コマンドの終了コード($LASTEXITCODE)で判定する(PowerShell 5.1では、cargoの標準エラーの出力がエラー扱いになるため)
$root = Split-Path -Parent $PSScriptRoot

# CEFのビルドに、cmake と ninja が要る。Visual Studio Build Tools に同梱のものを、この実行の間だけ使う
if (-not (Get-Command cmake -ErrorAction SilentlyContinue) -or -not (Get-Command ninja -ErrorAction SilentlyContinue)) {
    $vsCmake = Get-ChildItem "C:\Program Files*\Microsoft Visual Studio\*\*\Common7\IDE\CommonExtensions\Microsoft\CMake" -Directory -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if (-not $vsCmake) {
        throw "cmake と ninja が見つかりません。Visual Studio Build Tools の「C++ CMake tools」を入れてください"
    }
    $env:PATH = "$($vsCmake.FullName)\CMake\bin;$($vsCmake.FullName)\Ninja;$env:PATH"
}

# 1. 画面(ui/)をビルドする。裏側は ui/dist を埋め込む
Push-Location "$root\ui"
try {
    if (-not (Test-Path node_modules)) {
        npm install --no-fund --no-audit
        if ($LASTEXITCODE -ne 0) { throw "画面の依存を入れられませんでした" }
    }
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "画面のビルドに失敗しました" }
} finally {
    Pop-Location
}

# 2. 裏側をビルドし、CEFの本体と一緒に bundle/ へまとめる
Push-Location $root
try {
    $bundleArgs = @()
    if ($Release) { $bundleArgs += "--release" }
    cargo run -p bundle -- @bundleArgs
    if ($LASTEXITCODE -ne 0) { throw "まとめる処理に失敗しました" }
} finally {
    Pop-Location
}

# 3. 起動する
if ($Run) {
    Start-Process -FilePath "$root\bundle\browser.exe" -WorkingDirectory "$root\bundle"
}
