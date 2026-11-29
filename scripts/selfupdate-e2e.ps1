# Checks Freshet 2.0 updating itself, end to end, on a throwaway Windows VM (CI only).
#
# Installs an "old" build with Velopack's Setup, serves feeds from 127.0.0.1 and runs
# the app's headless --update-test against them: a missing signature, a tampered feed,
# a feed signed by another key and a corrupted package must all leave the old version
# in place; the genuine signed feed must update it. Settings and history in
# %LOCALAPPDATA%\Freshet must come through byte for byte.
#
# Never run this on a real PC: it installs and updates Freshet for the current user.
param(
    [Parameter(Mandatory)] [string] $Exe,      # Freshet.exe built with --features verify and FRESHET_UPDATE_PUBKEY
    [Parameter(Mandatory)] [string] $Secret,   # throwaway signing seed matching that key
    [Parameter(Mandatory)] [string] $OtherSecret,
    [string] $Old = '1.9.0',
    [string] $New = '1.9.1'
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'CI only: this installs Freshet for the current user.' }

$work = Join-Path $PWD 'e2e'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$work/pub", "$work/feeds" -Force | Out-Null
Copy-Item $Exe "$work/pub/Freshet.exe"

function Pack($version, $out) {
    vpk pack --packId BeepLabX.Freshet --packTitle Freshet --packVersion $version `
        --packDir "$work/pub" --mainExe Freshet.exe --runtime win-x64 --outputDir $out
    if ($LASTEXITCODE) { throw "vpk pack $version failed" }
}
function Sign($feed, $secret) {
    $env:FRESHET_FEED_KEY = $secret
    $saved = $env:FRESHET_UPDATE_PUBKEY
    Remove-Item Env:FRESHET_UPDATE_PUBKEY -ErrorAction SilentlyContinue
    cargo run -q --release -p feed-sign -- sign $feed
    $code = $LASTEXITCODE
    $env:FRESHET_UPDATE_PUBKEY = $saved
    Remove-Item Env:FRESHET_FEED_KEY
    if ($code) { throw "feed-sign failed for $feed" }
}

Pack $Old "$work/old"
Pack $New "$work/new"
# The feed holds exactly what a release publishes (see release.yml), so updating must
# work without Velopack's legacy RELEASES and assets.win.json files.
Get-ChildItem "$work/new" | Where-Object Name -notin 'BeepLabX.Freshet-win-Setup.exe', "BeepLabX.Freshet-$New-full.nupkg", 'releases.win.json' | Remove-Item
Get-ChildItem "$work/new" | Format-Table Name, Length

# Feeds: the genuine one and four that must be refused.
$good = "$work/feeds/good"
Copy-Item "$work/new" $good -Recurse
Sign "$good/releases.win.json" $Secret

$nosig = "$work/feeds/nosig"
Copy-Item "$work/new" $nosig -Recurse

$tampered = "$work/feeds/tampered"
Copy-Item $good $tampered -Recurse
# Still valid JSON with the same assets, but not the bytes that were signed.
[IO.File]::AppendAllText("$tampered/releases.win.json", ' ')

$otherkey = "$work/feeds/otherkey"
Copy-Item "$work/new" $otherkey -Recurse
Sign "$otherkey/releases.win.json" $OtherSecret

$corrupt = "$work/feeds/corrupt"
Copy-Item $good $corrupt -Recurse
$pkg = Get-ChildItem $corrupt -Filter '*-full.nupkg' | Select-Object -First 1
$bytes = [IO.File]::ReadAllBytes($pkg.FullName)
for ($i = $bytes.Length - 4096; $i -lt $bytes.Length - 2048; $i++) { $bytes[$i] = $bytes[$i] -bxor 0x5A }
[IO.File]::WriteAllBytes($pkg.FullName, $bytes)

# Settings and history as 1.x wrote them.
$data = Join-Path $env:LOCALAPPDATA 'Freshet'
New-Item -ItemType Directory "$data/history" -Force | Out-Null
[IO.File]::WriteAllText("$data/preferences.json", @'
{
  "ReduceMotion": false,
  "SilentInstall": true,
  "ScanOnLaunch": false,
  "LastScan": "오늘 09:12",
  "ExcludedIds": [
    "winget/Git.Git"
  ],
  "HiddenPackages": [
    {
      "Name": "카카오톡",
      "Id": "Kakao.KakaoTalk",
      "Source": "winget"
    }
  ]
}
'@)
[IO.File]::WriteAllText("$data/history/0f8fad5bd9cb469fa165708167f2a1b7.json", @'
{
  "RecordId": "0f8fad5bd9cb469fa165708167f2a1b7",
  "Started": "2026-11-10T21:04:11.5208531+09:00",
  "Finished": "2026-11-10T21:05:02.0012345+09:00",
  "Computer": "DESKTOP-1",
  "Name": "Git",
  "Id": "Git.Git",
  "Source": "winget",
  "Before": "2.55.0",
  "Target": "2.56.0",
  "After": "2.56.0",
  "Outcome": "success",
  "ExitCode": 0,
  "LogFile": null,
  "Detail": null
}
'@)
function DataHashes {
    Get-ChildItem $data -Recurse -File -Filter *.json |
        Where-Object { $_.FullName -notlike '*download-size-cache*' } |
        ForEach-Object { "$($_.FullName.Substring($data.Length)) $((Get-FileHash $_.FullName).Hash)" } | Sort-Object
}
$before = DataHashes

function StopFreshet {
    Get-Process Freshet -ErrorAction SilentlyContinue | Stop-Process -Force
}

$setup = Get-ChildItem "$work/old" -Filter '*Setup.exe' | Select-Object -First 1
Start-Process $setup.FullName -ArgumentList '--silent' -Wait
Start-Sleep 5
StopFreshet
$app = Join-Path $env:LOCALAPPDATA 'BeepLabX.Freshet/current/Freshet.exe'
if (-not (Test-Path $app)) { throw "not installed at $app" }

$server = Start-Process python -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '--directory', "$work/feeds" -PassThru -WindowStyle Hidden
$deadline = (Get-Date).AddSeconds(60)
while ($true) {
    try { Invoke-WebRequest http://127.0.0.1:8765/good/releases.win.json -UseBasicParsing | Out-Null; break }
    catch { if ((Get-Date) -gt $deadline) { throw 'feed server did not start' }; Start-Sleep 1 }
}

$failures = @()
function UpdateTest($feed, $expectCode, $expectCurrent) {
    $env:FRESHET_UPDATE_FEED = "http://127.0.0.1:8765/$feed/"
    # A GUI-subsystem exe: cmd /c waits for it (and not for the updater it may start)
    # and gives it a stdout file.
    $log = Join-Path $work "$feed-$expectCode.txt"
    cmd /c "`"$app`" --update-test > `"$log`" 2>&1"
    $code = $LASTEXITCODE
    $out = Get-Content $log -Raw
    Write-Output "[$feed] exit $code`n$out"
    if ($code -ne $expectCode) { $script:failures += "$feed`: exit $code, expected $expectCode" }
    if ($out -notmatch "current $([regex]::Escape($expectCurrent))") { $script:failures += "$feed`: current version is not $expectCurrent" }
}

UpdateTest nosig 5 $Old
UpdateTest tampered 5 $Old
UpdateTest otherkey 5 $Old
UpdateTest corrupt 6 $Old
UpdateTest good 0 $Old

# The updater waits for the test process to exit, swaps the folder and restarts the app.
$deadline = (Get-Date).AddMinutes(3)
do {
    Start-Sleep 3
    $nuspec = Get-ChildItem (Join-Path $env:LOCALAPPDATA 'BeepLabX.Freshet/current') -Filter 'sq.version' -ErrorAction SilentlyContinue
    $done = $nuspec -and ((Get-Content $nuspec.FullName -Raw) -match "<version>$([regex]::Escape($New))</version>")
} until ($done -or (Get-Date) -gt $deadline)
Start-Sleep 5
StopFreshet
if (-not $done) {
    $failures += 'the updater did not install the new version within 3 minutes'
    Get-ChildItem (Join-Path $env:LOCALAPPDATA 'BeepLabX.Freshet') -Recurse -Depth 2 | Format-Table FullName, Length
}

UpdateTest good 4 $New

Stop-Process $server -Force -ErrorAction SilentlyContinue
$after = DataHashes
if (Compare-Object $before $after) {
    $failures += 'settings or history changed'
    Compare-Object $before $after | Format-Table
}

if ($failures) {
    $failures | ForEach-Object { Write-Output "FAIL $_" }
    exit 1
}
Write-Output 'self-update e2e: all checks passed'
exit 0  # the last --update-test left exit code 4 behind
