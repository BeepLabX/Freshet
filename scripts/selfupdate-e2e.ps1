# Checks Freshet updating itself through the per-machine MSI, end to end, on a
# throwaway Windows VM (CI only).
#
# A: installs an "old" MSI, serves feeds from 127.0.0.1 and runs the app's headless
#    --update-test: a missing signature, a tampered feed, a feed signed by another key
#    and a corrupted MSI must all leave the old version in place; the genuine signed
#    feed must update it through the elevated --install-msi step.
# B: lays out a 2.2.x per-user copy (%LOCALAPPDATA%\BeepLabX.Freshet with a stand-in
#    Update.exe) and checks that the first normal start of the MSI copy removes it.
#    2.x is never moved to the MSI automatically.
# C: removes the MSI and checks nothing is left in Program Files.
# Settings and history in %LOCALAPPDATA%\Freshet must come through byte for byte.
#
# Never run this on a real PC: it installs, updates and removes Freshet machine-wide.
param(
    [Parameter(Mandatory)] [string] $Exe,      # Freshet.exe built with --features verify and FRESHET_UPDATE_PUBKEY

    [Parameter(Mandatory)] [string] $Secret,   # throwaway signing seed matching that key
    [Parameter(Mandatory)] [string] $OtherSecret,
    [string] $Old = '9.0.0',
    [string] $New = '9.0.1'
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'CI only: this installs Freshet for all users.' }

$work = Join-Path $PWD 'e2e'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$work/feeds" -Force | Out-Null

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
function Package($version, $out) {
    & (Join-Path $PSScriptRoot 'package.ps1') -Exe $Exe -Version $version -OutDir $out | Out-Host
}

Package $Old "$work/old"
Package $New "$work/new"

# Feeds: the genuine one and four that must be refused.
$good = "$work/feeds/good"
Copy-Item "$work/new" $good -Recurse
Sign "$good/releases.win.json" $Secret
$nosig = "$work/feeds/nosig"
Copy-Item "$work/new" $nosig -Recurse
$tampered = "$work/feeds/tampered"
Copy-Item $good $tampered -Recurse
[IO.File]::AppendAllText("$tampered/releases.win.json", ' ')
$otherkey = "$work/feeds/otherkey"
Copy-Item "$work/new" $otherkey -Recurse
Sign "$otherkey/releases.win.json" $OtherSecret
$corrupt = "$work/feeds/corrupt"
Copy-Item $good $corrupt -Recurse
$msi = Get-ChildItem $corrupt -Filter '*.msi' | Select-Object -First 1
$bytes = [IO.File]::ReadAllBytes($msi.FullName)
for ($i = $bytes.Length - 4096; $i -lt $bytes.Length - 2048; $i++) { $bytes[$i] = $bytes[$i] -bxor 0x5A }
[IO.File]::WriteAllBytes($msi.FullName, $bytes)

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
        # Caches Freshet refreshes on its own, not settings or history.
        Where-Object { $_.FullName -notlike '*download-size-cache*' -and $_.Name -ne 'known-issues.json' } |
        ForEach-Object { "$($_.FullName.Substring($data.Length)) $((Get-FileHash $_.FullName).Hash)" } | Sort-Object
}
$before = DataHashes

function StopFreshet { Get-Process Freshet -ErrorAction SilentlyContinue | Stop-Process -Force }
function Registered { (Get-ItemProperty 'HKLM:\Software\BeepLabX\Freshet' -ErrorAction SilentlyContinue).Version }
function WaitRegistered($version) {
    $deadline = (Get-Date).AddMinutes(3)
    while ((Registered) -ne $version -and (Get-Date) -lt $deadline) { Start-Sleep 3 }
    Start-Sleep 5
    StopFreshet
    return (Registered) -eq $version
}
function Msiexec([string[]]$arguments) {
    $p = Start-Process "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $arguments -Wait -PassThru
    if ($p.ExitCode -notin 0, 3010) { throw "msiexec $($arguments -join ' ') exited $($p.ExitCode)" }
}

$server = Start-Process python -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '--directory', "$work/feeds" -PassThru -WindowStyle Hidden
$deadline = (Get-Date).AddSeconds(60)
while ($true) {
    try { Invoke-WebRequest http://127.0.0.1:8765/good/releases.win.json -UseBasicParsing | Out-Null; break }
    catch { if ((Get-Date) -gt $deadline) { throw 'feed server did not start' }; Start-Sleep 1 }
}

$failures = @()
function UpdateTest($app, $feed, $expectCode, $expectCurrent) {
    # The elevated step inherits this on the runner (already elevated, so runas starts it directly).
    $env:FRESHET_UPDATE_FEED = "http://127.0.0.1:8765/$feed/"
    $log = Join-Path $work "$feed-$expectCode-$(Get-Random).txt"
    cmd /c "`"$app`" --update-test > `"$log`" 2>&1"
    $code = $LASTEXITCODE
    $out = Get-Content $log -Raw
    Write-Output "[$feed] exit $code`n$out"
    if ($code -ne $expectCode) { $script:failures += "$feed`: exit $code, expected $expectCode" }
    if ($out -notmatch "current $([regex]::Escape($expectCurrent))") { $script:failures += "$feed`: current version is not $expectCurrent" }
}

# --- A: per-machine update -------------------------------------------------------
Msiexec @('/i', (Get-ChildItem "$work/old" -Filter '*.msi')[0].FullName, '/qn', '/norestart')
$app = Join-Path $env:ProgramFiles 'Freshet\Freshet.exe'
if (-not (Test-Path $app)) { throw "not installed at $app" }
if ((Registered) -ne $Old) { throw "registered version is $(Registered), expected $Old" }
# Built-in Users may read and run, never write: that is what makes elevation safe.
$unsafe = [Security.AccessControl.FileSystemRights]'Write, Delete, DeleteSubdirectoriesAndFiles, ChangePermissions, TakeOwnership'
foreach ($path in (Split-Path $app), $app) {
    $acl = Get-Acl $path
    $bad = $acl.Access | Where-Object {
        $sid = $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value
        $_.AccessControlType -eq 'Allow' -and $sid -in 'S-1-5-32-545', 'S-1-5-11', 'S-1-1-0', 'S-1-5-4' -and ($_.FileSystemRights -band $unsafe)
    }
    if ($bad -or $acl.Owner -notmatch 'Administrators|SYSTEM') { $failures += "unsafe ACL on $path`: $($acl.Sddl)" }
}

UpdateTest $app nosig 5 $Old
UpdateTest $app tampered 5 $Old
UpdateTest $app otherkey 5 $Old
UpdateTest $app corrupt 6 $Old
UpdateTest $app good 0 $Old
if (-not (WaitRegistered $New)) { $failures += "the MSI update did not register $New within 3 minutes" }
UpdateTest $app good 4 $New

# --- B: a 2.2.x per-user copy is removed on the first normal start ----------------
$legacy = Join-Path $env:LOCALAPPDATA 'BeepLabX.Freshet'
function LegacyLayout {
    New-Item -ItemType Directory "$legacy/current" -Force | Out-Null
    # Stand-in uninstaller that exits at once whatever its arguments; Velopack's own
    # uninstaller is tested by Velopack and by the 2.2.2 release.
    Copy-Item "$env:SystemRoot\System32\whoami.exe" "$legacy/Update.exe" -Force
}
# The runner is elevated: a start from here must leave the per-user copy alone,
# because nothing from a user-writable folder may run elevated.
LegacyLayout
$log = Join-Path $env:TEMP 'remove-per-user-elevated.txt'
cmd /c "`"$app`" --remove-per-user-test > `"$log`" 2>&1"
Write-Output "[elevated] exit $LASTEXITCODE`n$(Get-Content $log -Raw)"
if (-not (Test-Path "$legacy/Update.exe")) { $failures += 'an elevated start removed the per-user copy' }
Remove-Item $legacy -Recurse -Force
# A normal start removes it. The runner is an administrator with UAC off, so every
# process it starts is elevated (runas /trustlevel too): use a throwaway standard
# account, which lays out its own 2.2.x copy and runs the check in its own profile.
$name = 'freshet-e2e'
$pw = [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(24)) + 'aA1!'
$machine = [ADSI]"WinNT://$env:COMPUTERNAME"
$account = $machine.Create('User', $name)
$account.SetPassword($pw)
$account.SetInfo()
# Performance Log Users: not an administrator, but holds the batch logon right a
# scheduled task needs (Users lacks it by default on Windows Server).
foreach ($group in 'Users', 'Performance Log Users') { ([ADSI]"WinNT://$env:COMPUTERNAME/$group,group").Add($account.Path) }
$out = 'C:\Users\Public\freshet-e2e'
New-Item -ItemType Directory $out -Force | Out-Null
icacls $out /grant "${name}:(OI)(CI)M" | Out-Null
$log = Join-Path $out 'log.txt'
# Run as a scheduled task: a real logon of that account with its own profile and
# environment (Start-Process -Credential hands over this runner's, so the known
# folders resolve to the runner's profile).
$run = Join-Path $out 'run.ps1'
[IO.File]::WriteAllText($run, @"
`$legacy = Join-Path ([Environment]::GetFolderPath('LocalApplicationData', 'DoNotVerify')) 'BeepLabX.Freshet'
New-Item -ItemType Directory "`$legacy\current" -Force | Out-Null
Copy-Item "`$env:SystemRoot\System32\whoami.exe" "`$legacy\Update.exe" -Force
"layout: `$(whoami) `$legacy `$(Test-Path "`$legacy\Update.exe")" | Out-File '$log' -Encoding utf8
& '$app' --remove-per-user-test 2>&1 | Out-File '$log' -Append -Encoding utf8
"per-user copy: `$(if (Test-Path `$legacy) { 'left' } else { 'gone' })" | Out-File '$log' -Append -Encoding utf8
"@)
$action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$run`"" -WorkingDirectory $out
Register-ScheduledTask -TaskName 'freshet-e2e' -Action $action -User $name -Password $pw -RunLevel Limited -Force | Out-Null
Start-ScheduledTask -TaskName 'freshet-e2e'
$deadline = (Get-Date).AddMinutes(3)
while (-not ((Test-Path $log) -and (Get-Content $log -Raw) -match 'per-user copy') -and (Get-Date) -lt $deadline) { Start-Sleep 2 }
Get-ScheduledTaskInfo -TaskName 'freshet-e2e' | Format-List LastRunTime, LastTaskResult | Out-Host
Unregister-ScheduledTask -TaskName 'freshet-e2e' -Confirm:$false
$result = if (Test-Path $log) { Get-Content $log -Raw } else { 'no output' }
Write-Output "[standard user] $result"
if ($result -notmatch 'elevated false' -or $result -notmatch 'removed true' -or $result -notmatch 'per-user copy: gone') {
    $failures += 'a normal start of the MSI copy left the 2.2.x per-user copy behind'
}
$machine.Delete('User', $name)
Remove-Item $legacy -Recurse -Force -ErrorAction SilentlyContinue
# --- C: uninstall leaves no files behind ------------------------------------------
Msiexec @('/x', (Get-ChildItem "$work/new" -Filter '*.msi')[0].FullName, '/qn', '/norestart')
$folder = Join-Path $env:ProgramFiles 'Freshet'
if (Test-Path $folder) { $failures += "uninstall left $folder behind: $((Get-ChildItem $folder -Recurse -Force).FullName -join ', ')" }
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
exit 0
