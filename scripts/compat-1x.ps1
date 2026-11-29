# Opens the C# 1.x app on a settings file written by 2.0 (CI only).
# Going back to 1.x must keep holds, hidden apps and settings: 1.x must not treat the
# file as damaged (it would set it aside as preferences.json.corrupt and use the backup).
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'CI only: this replaces the Freshet profile.' }
$data = Join-Path $env:LOCALAPPDATA 'Freshet'
New-Item -ItemType Directory -Path $data -Force | Out-Null
Get-ChildItem $data -Filter 'preferences.json*' | Remove-Item -Force
Copy-Item (Join-Path $PSScriptRoot '../tests/fixtures/preferences-2.0.json') (Join-Path $data 'preferences.json')

$p = Start-Process -FilePath $Exe -PassThru
$watch = [Diagnostics.Stopwatch]::StartNew()
while ($p.MainWindowHandle -eq 0 -and $watch.ElapsedMilliseconds -lt 60000) { Start-Sleep -Milliseconds 50; $p.Refresh() }
Start-Sleep -Seconds 5
$alive = -not $p.HasExited
if ($alive) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }

$failures = @()
if (-not $alive) { $failures += '1.x exited by itself' }
if ($p.MainWindowHandle -eq 0 -and $alive) { $failures += '1.x showed no window' }
$set = Get-ChildItem $data -Filter 'preferences.json.corrupt*'
if ($set) { $failures += "1.x set the file aside: $($set.Name -join ', ')" }
$text = Get-Content (Join-Path $data 'preferences.json') -Raw -Encoding utf8
foreach ($want in 'winget/Git.Git', 'Kakao.KakaoTalk') {
    if ($text -notlike "*$want*") { $failures += "lost $want" }
}
if ($failures) { $failures | ForEach-Object { "FAIL $_" }; exit 1 }
'1.x opens a 2.0 settings file and keeps holds and hidden apps'
