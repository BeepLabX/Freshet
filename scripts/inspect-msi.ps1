param([Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = 'Stop'
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.OpenDatabase((Resolve-Path -LiteralPath $Msi).Path, 0)
function Rows([string]$sql) {
    $view = $db.OpenView($sql)
    $null = $view.Execute()
    try {
        while ($null -ne ($r = $view.Fetch())) {
            # FieldCount is a parameterized COM property PowerShell reads as empty; count the selected columns instead.
            $n = ([regex]::Matches(($sql -split ' FROM ')[0], '`')).Count / 2
            $cols = for ($i=1; $i -le $n; $i++) { $r.StringData($i) }
            $cols -join '|'
        }
    } finally { $null = $view.Close() }
}
$props = Rows 'SELECT `Property`,`Value` FROM `Property`'
$dirs = Rows 'SELECT `Directory`,`Directory_Parent`,`DefaultDir` FROM `Directory`'
$files = @(Rows 'SELECT `FileName` FROM `File`' | ForEach-Object { ($_ -split '\|')[-1] } | Sort-Object)
$acl = @(Rows 'SELECT `Table`,`SDDLText`,`LockObject` FROM `MsiLockPermissionsEx`')
$tables = Rows 'SELECT `Name` FROM `_Tables`'
# Custom actions only behind wizard buttons (start Freshet, print the licence): they run in the
# wizard's unprivileged process. None in a sequence, none deferred (the elevated service).
if ('CustomAction' -in $tables) {
    $sequenced = foreach ($table in 'InstallExecuteSequence', 'AdminExecuteSequence', 'AdvtExecuteSequence', 'InstallUISequence', 'AdminUISequence') {
        if ($table -in $tables) { Rows "SELECT ``Action`` FROM ``$table``" }
    }
    foreach ($row in Rows 'SELECT `Action`,`Type` FROM `CustomAction`') {
        $action, $type = $row -split '\|'
        if ($action -in $sequenced -or ([int]$type -band 1024)) { throw "Custom action outside the wizard: $action" }
    }
}
if ('ALLUSERS|1' -notin $props -or 'UpgradeCode|{E064DC76-1BE2-41A9-B6EA-7730683F55B7}' -notin $props -or 'AppFolder|ProgramFiles64Folder|Freshet' -notin $dirs) { throw 'Invalid machine scope, directory or upgrade family' }
if (Compare-Object $files @('Freshet.exe','LICENSE.txt','Pretendard-OFL.txt','THIRD-PARTY-NOTICES.txt')) { throw "Unexpected files: $files" }
if ('CreateFolder|O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)|AppFolder' -notin $acl) { throw 'Missing protected folder ACL' }
foreach ($id in (Rows 'SELECT `File` FROM `File`')) {
    if ("File|O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;BU)|$id" -notin $acl) { throw "Missing ACL for $id" }
}
if ('StartMenu|ProgramMenuFolder|[#FreshetExe]' -notin (Rows 'SELECT `Shortcut`,`Directory_`,`Target` FROM `Shortcut`')) { throw 'Missing Start Menu shortcut to Freshet.exe' }
if ('ARPPRODUCTICON|Freshet.ico' -notin $props) { throw 'Missing Settings > Apps icon' }
"MSI: $Msi"; $props | Where-Object { $_ -match '^(ProductVersion|UpgradeCode|ALLUSERS)\|' }; $dirs; $files; $acl
