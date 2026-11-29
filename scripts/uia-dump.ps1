# Prints the UI Automation tree of a running app window, as screen readers see it.
# Read-only; used on CI to compare what Narrator can reach in the C# and Rust builds.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string[]]$Arguments = @(),
    [int]$Depth = 12,
    [int]$Limit = 400
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$p = if ($Arguments.Count) { Start-Process -FilePath $Exe -ArgumentList $Arguments -PassThru } else { Start-Process -FilePath $Exe -PassThru }
try {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($p.MainWindowHandle -eq 0 -and $watch.ElapsedMilliseconds -lt 60000) { Start-Sleep -Milliseconds 100; $p.Refresh() }
    Start-Sleep -Seconds 3
    $root = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $script:count = 0
    function Walk($element, [int]$level) {
        if ($null -eq $element -or $level -gt $Depth -or $script:count -ge $Limit) { return }
        $script:count++
        $c = $element.Current
        $type = $c.ControlType.ProgrammaticName -replace '^ControlType\.', ''
        $patterns = ($element.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName -replace 'PatternIdentifiers\.Pattern$', '' }) -join ','
        $state = @()
        if (-not $c.IsEnabled) { $state += 'disabled' }
        if ($c.IsKeyboardFocusable) { $state += 'focusable' }
        Write-Output ('{0}{1} "{2}" [{3}] {4}' -f ('  ' * $level), $type, $c.Name, $patterns, ($state -join ' '))
        $child = $walker.GetFirstChild($element)
        while ($null -ne $child) { Walk $child ($level + 1); $child = $walker.GetNextSibling($child) }
    }
    Walk $root 0
    Write-Output "-- $script:count elements"
} finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
}
