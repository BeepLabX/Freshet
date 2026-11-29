# Measures package size, startup time and memory of a Freshet build.
# Runs only on disposable CI machines: it writes a test profile to %LOCALAPPDATA%\Freshet
# with ScanOnLaunch disabled so no winget command runs while measuring.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Label,
    [string]$Package,
    [string[]]$Arguments = @(),
    [int]$Runs = 6,
    [int]$ColdRuns = 5,
    [string]$Output = 'measure.json'
)
$ErrorActionPreference = 'Stop'
trap { Write-Host $_.ScriptStackTrace; break }
# PowerShell names are case-insensitive: $samples must not be called $runs (it would hit [int]$Runs).
if ($env:CI -ne 'true') { throw 'measure.ps1 runs only on CI machines (CI=true). It replaces the Freshet profile.' }
$data = Join-Path $env:LOCALAPPDATA 'Freshet'
New-Item -ItemType Directory -Path $data -Force | Out-Null
'{ "ScanOnLaunch": false, "LastScan": "측정", "ExcludedIds": [], "HiddenPackages": [] }' |
    Set-Content -LiteralPath (Join-Path $data 'preferences.json') -Encoding utf8
$samples = @()
for ($i = 0; $i -lt $Runs; $i++) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $p = if ($Arguments.Count) { Start-Process -FilePath $Exe -ArgumentList $Arguments -PassThru } else { Start-Process -FilePath $Exe -PassThru }
    $null = $p.WaitForInputIdle(60000)
    while ($p.MainWindowHandle -eq 0 -and $watch.ElapsedMilliseconds -lt 60000) { Start-Sleep -Milliseconds 5; $p.Refresh() }
    $window = $watch.ElapsedMilliseconds
    Start-Sleep -Seconds 5
    $p.Refresh()
    $samples += [pscustomobject]@{
        run = $i; window_ms = $window
        working_set_mb = [math]::Round($p.WorkingSet64 / 1MB, 1)
        private_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        peak_working_set_mb = [math]::Round($p.PeakWorkingSet64 / 1MB, 1)
        threads = $p.Threads.Count
    }
    Stop-Process -Id $p.Id -Force
    $p.WaitForExit()
    Start-Sleep -Seconds 1
}
# First start of a file Windows has not seen yet (right after an install or update):
# each run starts a fresh copy, so the file system and antivirus checks are not warm.
$cold = @()
for ($i = 0; $i -lt $ColdRuns; $i++) {
    $dir = Join-Path $env:RUNNER_TEMP ("cold-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $dir | Out-Null
    $copy = Join-Path $dir (Split-Path $Exe -Leaf)
    Copy-Item -LiteralPath $Exe -Destination $copy
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $p = if ($Arguments.Count) { Start-Process -FilePath $copy -ArgumentList $Arguments -PassThru } else { Start-Process -FilePath $copy -PassThru }
    $null = $p.WaitForInputIdle(60000)
    while ($p.MainWindowHandle -eq 0 -and $watch.ElapsedMilliseconds -lt 60000) { Start-Sleep -Milliseconds 5; $p.Refresh() }
    $cold += $watch.ElapsedMilliseconds
    Stop-Process -Id $p.Id -Force
    $p.WaitForExit()
    Start-Sleep -Seconds 1
}
$warm = $samples | Select-Object -Skip 1
function Median([object[]]$Values) {
    $sorted = @($Values | Sort-Object)
    $middle = [int][math]::Floor(($sorted.Count - 1) / 2)
    $sorted[$middle]
}
$result = [ordered]@{
    label = $Label
    exe_bytes = (Get-Item -LiteralPath $Exe).Length
    package_bytes = if ($Package) { (Get-Item -LiteralPath $Package).Length } else { $null }
    first_window_ms = $samples[0].window_ms
    cold_window_ms_median = if ($cold.Count) { Median $cold } else { $null }
    cold_window_ms = $cold
    warm_window_ms_median = Median ($warm.window_ms)
    working_set_mb_median = Median ($warm.working_set_mb)
    private_mb_median = Median ($warm.private_mb)
    peak_working_set_mb_median = Median ($warm.peak_working_set_mb)
    runs = $samples
}
$json = $result | ConvertTo-Json -Depth 4 -Compress
Set-Content -LiteralPath $Output -Value $json -Encoding utf8
# Readable through the check-run annotations API as well as the job log.
Write-Output ("::notice title=measure {0}::{1}" -f $Label, $json)
