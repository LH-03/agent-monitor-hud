# Runs real install/rollback/uninstall scripts in a disposable Windows profile.
# Build the release exe first. Use -Exe for a non-default cargo target folder.
[CmdletBinding()]
param([string]$Exe, [switch]$RunFixture)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $RunFixture) {
    if (-not $Exe) {
        $Exe = @('target\release\AgentMonitorHUD.exe', '..\.native-build\release\AgentMonitorHUD.exe') |
            ForEach-Object { Join-Path $root $_ } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    }
    if (-not $Exe) { throw 'Build the release executable first.' }
    $Exe = (Resolve-Path -LiteralPath $Exe).Path
    $temp = (Get-Item -LiteralPath $env:TEMP).FullName
    $dir = Join-Path $temp ('hud-setup-' + [Guid]::NewGuid().ToString('N'))
    New-Item -Path $dir -ItemType Directory | Out-Null
    try {
        $child = New-Object Diagnostics.ProcessStartInfo
        $child.FileName = (Get-Process -Id $PID).Path
        $child.Arguments = "-NoProfile -ExecutionPolicy Bypass -File ""$PSCommandPath"" -Exe ""$Exe"" -RunFixture"
        $child.UseShellExecute = $false
        $child.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
        $child.EnvironmentVariables['USERPROFILE'] = $dir
        $child.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $dir 'Local'
        $child.EnvironmentVariables['APPDATA'] = Join-Path $dir 'Roaming'
        $child.EnvironmentVariables['CODEX_HOME'] = Join-Path $dir '.codex'
        $child.EnvironmentVariables['CODEX_MONITOR_HUD_INSTALL_SANDBOX'] = '1'
        $process = [Diagnostics.Process]::Start($child)
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw 'HUD installation tests failed.' }
    } finally {
        $item = Get-Item -LiteralPath $dir -Force
        if ($item.Parent.FullName -eq $temp -and $item.Name -match '^hud-setup-[0-9a-f]{32}$' -and
            -not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $item.FullName -Recurse -Force
        }
    }
    return
}

$profileDir = Get-Item -LiteralPath $HOME
if ($env:CODEX_MONITOR_HUD_INSTALL_SANDBOX -ne '1' -or
    $profileDir.Parent.FullName -ne (Get-Item -LiteralPath $env:TEMP).FullName -or
    $profileDir.Name -notmatch '^hud-setup-[0-9a-f]{32}$' -or
    $env:LOCALAPPDATA -ne (Join-Path $HOME 'Local') -or $env:CODEX_HOME -ne (Join-Path $HOME '.codex')) {
    throw 'Refusing to run outside the isolated profile.'
}
$dist = Join-Path $HOME 'Package'
$plugin = Join-Path $HOME 'plugins\codex-monitor-hud'
$manifest = Join-Path $plugin '.codex-plugin\plugin.json'
$other = Join-Path $HOME '.codex\plugins\cache\local\codex-monitor-hud\user-backup\keep.txt'
$market = Join-Path $HOME '.agents\plugins\marketplace.json'
$settings = Join-Path $env:LOCALAPPDATA 'CodexMonitorHUD\settings.json'
Copy-Item -LiteralPath (Join-Path $root 'package') -Destination $dist -Recurse
Copy-Item -LiteralPath (Join-Path $root 'scripts') -Destination $dist -Recurse
New-Item -ItemType Directory -Path (Join-Path $dist 'bin') | Out-Null
Copy-Item -LiteralPath $Exe -Destination (Join-Path $dist 'bin\AgentMonitorHUD.exe')
foreach ($file in $other, $market, $settings) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $file) | Out-Null
}
[IO.File]::WriteAllText($other, 'untouched')
[IO.File]::WriteAllText($settings, '{"sentinel":"kept"}')
[IO.File]::WriteAllText($market, '{"name":"personal","plugins":[{"name":"other"}]}')
function Invoke-FixtureInstall {
    & (Join-Path $dist 'scripts\install.ps1') -NoStart | Out-Null
}
function Assert-SetupState([string]$Version) {
    if ($Version) {
        $actual = (Get-Content -LiteralPath $manifest -Encoding UTF8 -Raw | ConvertFrom-Json).version
        if ($actual -ne $Version) { throw "Unexpected installed version $actual" }
    } elseif (Test-Path -LiteralPath $plugin) { throw 'Uninstall left the installed plugin in place.' }
    $entries = (Get-Content -LiteralPath $market -Raw | ConvertFrom-Json).plugins
    if (@($entries | Where-Object { $_.name -eq 'other' }).Count -ne 1 -or
        @($entries | Where-Object { $_.name -eq 'codex-monitor-hud' }).Count -ne [int][bool]$Version -or
        [IO.File]::ReadAllText($other) -ne 'untouched' -or [IO.File]::ReadAllText($settings) -ne '{"sentinel":"kept"}') {
        throw 'Marketplace, unrelated cache, or settings changed unexpectedly.'
    }
}
function Assert-InstallRejected {
    try { Invoke-FixtureInstall } catch { return }
    throw 'Expected installer to reject the incomplete transaction.'
}
$current = (Get-Content -LiteralPath (Join-Path $dist '.codex-plugin\plugin.json') -Encoding UTF8 -Raw | ConvertFrom-Json).version
Invoke-FixtureInstall
Assert-SetupState $current
Invoke-FixtureInstall
Assert-SetupState $current
[IO.File]::WriteAllText($manifest,'{"name":"codex-monitor-hud","version":"3.3.0"}')
Rename-Item -LiteralPath (Join-Path $dist 'scripts\uninstall.ps1') -NewName 'missing.ps1'
Assert-InstallRejected
Assert-SetupState '3.3.0'
Rename-Item -LiteralPath (Join-Path $dist 'scripts\missing.ps1') -NewName 'uninstall.ps1'
Invoke-FixtureInstall
Assert-SetupState $current
& (Join-Path $dist 'scripts\rollback.ps1') | Out-Null
Assert-SetupState '3.3.0'
Invoke-FixtureInstall
$marker = Join-Path $plugin 'original.txt'
[IO.File]::WriteAllText($marker,'prior')
$lock = [IO.File]::Open($market, 'Open', 'Read', 'Read')
try { Assert-InstallRejected } finally { $lock.Dispose() }
if (-not (Test-Path -LiteralPath $marker)) { throw 'Failed commit did not restore the original folder.' }
Assert-SetupState $current
& (Join-Path $dist 'scripts\uninstall.ps1') | Out-Null
Assert-SetupState ''
Write-Output 'HUD setup checks passed.'
