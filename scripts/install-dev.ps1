#Requires -RunAsAdministrator
<#
.SYNOPSIS
  安裝開發版：「動物園輸入法 開發版」是另一套獨立的輸入法（自己的鍵盤清單項目、資料資料夾 %APPDATA%\ZooType-dev），
  不會動到正式版。建置結果放進 Program Files\ZooType-dev\dev-<日期時間>-<commit>，再執行共用的 install.ps1。
.DESCRIPTION
  先以一般權限執行：cargo build-dev、cargo build-dev-x86（見 .cargo/config.toml）、scripts/fetch-dict.sh
  再以系統管理員身分執行本腳本。

  每次都裝到新的資料夾：已開著的 App 繼續用舊版，重開 App 後才換新版（新舊版本並存）。
#>
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\dev\release'
$dict = Join-Path $root 'assets\dict'
$base = Join-Path $env:ProgramFiles 'ZooType-dev'

# 32 位元的 App（例如 PCMan）只能載入 32 位元的輸入法 DLL
$dll32 = Join-Path $root 'target\dev\i686-pc-windows-msvc\release\zoo_type.dll'
$binaries = @("$release\zoo_type.dll", "$release\zoo-type-service.exe", "$release\zoo-type-settings.exe")
foreach ($f in $binaries + $dll32 + "$dict\static_dict.bin") {
    if (-not (Test-Path $f)) { throw "找不到 $f；請先 cargo build-dev、cargo build-dev-x86 並執行 scripts/fetch-dict.sh" }
}
# 本腳本不建置：最後一次建置比原始碼舊就拒絕安裝（cargo 只重建有變動的，所以看最新的那個檔），免得資料夾標著新的 commit、裝的卻是舊程式
# 32 位元的 DLL 另外建置，自己比一次（它沒變而 64 位元的變了時，最新的那個檔不代表它）
$newest = Get-ChildItem (Join-Path $root 'crates'), (Join-Path $root 'Cargo.lock') -Recurse -File -Include *.rs, *.slint, *.toml, *.lock, *.txt, *.rc, *.ico |
    Where-Object { $_.FullName -notmatch '\\(target|tests|examples|benches)\\' } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
$built = ($binaries | ForEach-Object { (Get-Item $_).LastWriteTime } | Measure-Object -Maximum).Maximum
if ($newest.LastWriteTime -gt $built) {
    throw "建置結果比原始碼舊（$($newest.FullName) 改過）；請先 cargo build-dev"
}
$tsfNewest = Get-ChildItem (Join-Path $root 'crates\zct-tsf'), (Join-Path $root 'crates\zct-core'), (Join-Path $root 'crates\zct-ipc'), (Join-Path $root 'Cargo.lock') -Recurse -File -Include *.rs, *.toml, *.lock, *.rc, *.ico |
    Where-Object { $_.FullName -notmatch '\\(target|tests|examples|benches)\\' } |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if ($tsfNewest.LastWriteTime -gt (Get-Item $dll32).LastWriteTime) {
    throw "32 位元的 DLL 比原始碼舊（$($tsfNewest.FullName) 改過）；請先 cargo build-dev-x86"
}

$commit = (& git -C $root rev-parse --short HEAD 2>$null)
if (-not $commit) { $commit = 'unknown' }
if (& git -C $root status --porcelain 2>$null) { $commit = "$commit-dirty" }
$dest = Join-Path $base "dev-$(Get-Date -Format yyyyMMdd-HHmmss)-$commit"

Write-Host "安裝到 $dest"
# 只結束開發版的設定程式（正式版的不動）
Get-Process zoo-type-settings -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith("$base\", 'OrdinalIgnoreCase') } | Stop-Process -Force
New-Item -ItemType Directory -Force -Path $dest, "$dest\dict" | Out-Null
Copy-Item "$release\zoo_type.dll", "$release\zoo-type-service.exe", "$release\zoo-type-settings.exe" $dest
Copy-Item $dll32 (Join-Path $dest 'zoo_type_x86.dll')
Copy-Item "$dict\*" "$dest\dict"

& (Join-Path $PSScriptRoot 'install.ps1') -Dest $dest -Part All -Channel dev
Write-Host '已開啟的 App 繼續使用舊版，重新開啟後才會使用新版。'
