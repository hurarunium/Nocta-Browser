# Nocta を、画面のビルドから起動できる形(bundle/)まで、まとめて作る(Windows)
# 使い方: .\scripts\build.ps1 [-Release] [-Destination <フォルダ>] [-Run]
# 出力先は bundle\。-Release のときは bundle\release\(普段使いの版を、デバッグ版のビルドで上書きしないため)
# -Release と一緒に -Destination を付けると、できたものをそのフォルダへ写す(普段はそこから起動する)
param(
    [switch]$Release,
    [string]$Destination,
    [switch]$Run
)

# 失敗は、各コマンドの終了コード($LASTEXITCODE)で判定する(PowerShell 5.1では、cargoの標準エラーの出力がエラー扱いになるため)
$root = Split-Path -Parent $PSScriptRoot
$output = if ($Release) { "$root\bundle\release" } else { "$root\bundle" }

if ($Destination -and -not $Release) { throw "-Destination は -Release と一緒に使ってください" }

# 動いている Nocta のファイルは上書きできず、新旧が混ざってしまうので、先に断る
if ($Destination) { $Destination = [IO.Path]::GetFullPath($Destination).TrimEnd('\') }
$running = Get-Process Nocta -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and (Split-Path -Parent $_.Path) -in @($output, $Destination) } | Select-Object -First 1
if ($running) {
    throw "Nocta($($running.Path))が動いています。終了してから、もう一度実行してください"
}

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

# 3. 写す。起動に要らないもの(デバッグの情報・ビルド用のファイル・ログ)は除く
if ($Destination) {
    robocopy $output $Destination /E /XF *.pdb *.lib CMakeLists.txt debug.log /NFL /NDL /NJH /NJS /NP
    # robocopy は、8以上のときだけ失敗
    if ($LASTEXITCODE -ge 8) { throw "$Destination へ写せませんでした" }
    $global:LASTEXITCODE = 0
    $output = $Destination
    Write-Host "写した先: $output\Nocta.exe"
}

# 4. 起動する
if ($Run) {
    Start-Process -FilePath "$output\Nocta.exe" -WorkingDirectory $output
}
