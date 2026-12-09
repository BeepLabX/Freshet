param(
    [string]$Exe = 'target/release/Freshet.exe',
    [string]$OutDir,
    [string]$Wix,
    [string]$LegacyFeed,  # the v2.2.2 notice release's feed (signature checked by the caller)
    [string]$Version  # CI tests only: package the same exe under another MSI version
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$version = if ($Version) { $Version } else { (Get-Item -LiteralPath $Exe).VersionInfo.ProductVersion.Split('+')[0] }
if ($version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') { throw "Invalid MSI product version: $version" }
$v = [Version]$version
if ($v.Major -gt 255 -or $v.Minor -gt 255 -or $v.Build -gt 65535) { throw 'Version exceeds Windows Installer limits' }
if (!$OutDir) { $OutDir = Join-Path $root "artifacts/releases/$version" }
$OutDir = [IO.Directory]::CreateDirectory($OutDir).FullName
if (!$Wix) {
    $Wix = Join-Path $root '.tools/wix-5.0.2/wix.exe'
    if (!(Test-Path -LiteralPath $Wix)) { $Wix = (Get-Command wix -CommandType Application).Source }
}
if ((& $Wix --version) -notmatch '^5\.0\.2(\+|$)') { throw 'Requires WiX CLI 5.0.2' }
$work = [IO.Directory]::CreateDirectory((Join-Path $root ('.work/msi/' + [guid]::NewGuid()))).FullName
$notices = Join-Path $work 'THIRD-PARTY-NOTICES.txt'
python -I (Join-Path $root 'scripts/rust-notices.py') $notices
if ($LASTEXITCODE) { throw 'Rust notices failed' }
# The wizard pages; the extension's version is pinned like the CLI's.
$ui = 'WixToolset.UI.wixext/5.0.2'
& $Wix extension add -g $ui
if ($LASTEXITCODE) { throw 'WiX UI extension install failed' }
# The licence page shows LICENSE as RTF; \uN? keeps non-ASCII characters.
$licenseRtf = Join-Path $work 'License.rtf'
$body = (Get-Content -LiteralPath (Join-Path $root 'LICENSE') -Raw).TrimEnd() -replace '\r?\n', "`n"
$escaped = -join ($body.ToCharArray() | ForEach-Object {
    if ($_ -eq "`n") { "\par`n" } elseif ('\{}'.Contains($_)) { "\$_" } elseif ([int]$_ -gt 127) { "\u$(([int]$_ + 32768) % 65536 - 32768)?" } else { $_ }
})
[IO.File]::WriteAllText($licenseRtf, "{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\fs18 $escaped\par}", [Text.Encoding]::ASCII)
$name = "Freshet-$version-win-x64.msi"
$msi = Join-Path $OutDir $name
& $Wix build (Join-Path $root 'release/Freshet.wxs') -arch x64 -culture ko-KR -ext $ui -d "Root=$root" -d "Exe=$Exe" -d "Notices=$notices" -d "Version=$version" -d "LicenseRtf=$licenseRtf" -intermediateFolder $work -pdbtype none -o $msi
if ($LASTEXITCODE) { throw 'WiX build failed' }
$assets = @()
if ($LegacyFeed) {
    # 2.0–2.2 read only Assets: they update to the 2.2.2 notice build, which links to this MSI.
    $assets = @((Get-Content -LiteralPath $LegacyFeed -Raw | ConvertFrom-Json).Assets)
    if ($assets.Count -ne 1 -or $assets[0].FileName -cne 'BeepLabX.Freshet-2.2.2-full.nupkg' -or $assets[0].Version -ne '2.2.2') { throw 'Expected the 2.2.2 notice package' }
    $legacy = Join-Path (Split-Path -Parent $LegacyFeed) $assets[0].FileName
    if ((Get-FileHash -LiteralPath $legacy).Hash -ne $assets[0].SHA256) { throw '2.2.2 package hash mismatch' }
    Copy-Item -LiteralPath $legacy -Destination $OutDir
}
$feed = [ordered]@{ Assets=$assets; Msi=[ordered]@{
    Product='BeepLabX.Freshet'; Role='per-machine-msi'; Platform='win-x64'; Version=$version
    Generation=([long]$v.Major * 16777216 + $v.Minor * 65536 + $v.Build)
    FileName=$name; Length=(Get-Item -LiteralPath $msi).Length; SHA256=(Get-FileHash -LiteralPath $msi).Hash.ToLowerInvariant()
} }
[IO.File]::WriteAllText((Join-Path $OutDir 'releases.win.json'), ($feed | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
& (Join-Path $PSScriptRoot 'inspect-msi.ps1') -Msi $msi
