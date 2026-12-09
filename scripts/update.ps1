# cef クレート(CEF の本体と組)を新しい版に上げて、Nocta をビルドし直す(Windows)
# 使い方: .\scripts\update.ps1 [-Version 158.1.0]   版を省くと、crates.io のいちばん新しい安定版にする
# 自動の入れ替えはしない。終わったら、git diff で Cargo.toml・Cargo.lock の変わりを確かめてからコミットする
param([string]$Version = "")
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Version) {
    # crates.io は、問い合わせる側の名前(User-Agent)を求める。個人の情報は入れない
    $info = Invoke-RestMethod -Uri "https://crates.io/api/v1/crates/cef" -UserAgent "Nocta update script"
    $Version = ($info.crate.max_stable_version -split '\+')[0]
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "版の形が違います: '$Version'(158.1.0 の形で渡してください)"
}

$toml = Get-Content Cargo.toml -Raw -Encoding UTF8
if ($toml -notmatch 'cef = \{ version = "=([^"]+)"') { throw "Cargo.toml に cef の版が見つかりません" }
$current = $Matches[1]
if ($current -eq $Version) {
    Write-Host "すでに cef $Version です"
    exit 0
}
Write-Host "cef を $current から $Version に上げます"

# 1. 版を書き換え、Cargo.lock を合わせる
$toml = $toml.Replace("cef = { version = `"=$current`"", "cef = { version = `"=$Version`"")
[System.IO.File]::WriteAllText((Join-Path $root "Cargo.toml"), $toml, (New-Object System.Text.UTF8Encoding $false))
cargo update -p cef --precise $Version
if ($LASTEXITCODE -ne 0) { throw "cargo update に失敗しました" }

# 2. ビルドし直す(CEF の本体は、ビルドのときに新しい版が落とされる)
& (Join-Path $PSScriptRoot "build.ps1")
if ($LASTEXITCODE -ne 0) { throw "ビルドに失敗しました" }

Write-Host "更新しました(cef $Version)。Nocta を起動し直して、ページが開けることを確かめてください"
