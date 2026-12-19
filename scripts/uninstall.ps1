# Removes Agent Monitor HUD 4.x for the current user: the plugin folder, its
# Codex cache copies, the personal
# marketplace entry and the settings shortcuts.
#
# Kept: settings in %LOCALAPPDATA%\CodexMonitorHUD (pass -RemoveSettings to
# delete them too) and any 3.x rollback copy under ~/plugins.
param([switch]$RemoveSettings)
$ErrorActionPreference = 'Stop'
$pluginName = 'codex-monitor-hud'
$plugins = Join-Path $HOME 'plugins'
$plugin = Join-Path $plugins $pluginName
$cacheRoot = Join-Path $HOME ".codex\plugins\cache\local\$pluginName"
$marketplacePath = Join-Path $HOME '.agents\plugins\marketplace.json'
$sandbox = [bool]$env:CODEX_MONITOR_HUD_INSTALL_SANDBOX
$desktopDir = if ($sandbox) { Join-Path $HOME 'Desktop' } else { [Environment]::GetFolderPath('Desktop') }
$programsDir = if ($sandbox) { Join-Path $HOME 'Programs' } else { [Environment]::GetFolderPath('Programs') }

# Run from a temporary copy: this script may live inside the folder being removed.
if ($PSCommandPath -and -not $PSCommandPath.StartsWith($env:TEMP, [StringComparison]::OrdinalIgnoreCase)) {
    $copy = Join-Path $env:TEMP ("agent-monitor-hud-uninstall-" + [Guid]::NewGuid().ToString("N") + ".ps1")
    try {
        Copy-Item -LiteralPath $PSCommandPath -Destination $copy
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $copy @(if ($RemoveSettings) { '-RemoveSettings' })
        $status = $LASTEXITCODE
    } finally { Remove-Item -LiteralPath $copy -Force -ErrorAction SilentlyContinue }
    exit $status
}

# Only operate on ordinary directories owned by this plugin. Other cache
# entries, backup folders and user-created Start menu items are left alone.
function Test-HudFolder([string]$Directory, [string]$Pattern) {
    $dir = Get-Item -LiteralPath $Directory -Force -ErrorAction SilentlyContinue
    if (-not $dir -or -not $dir.PSIsContainer -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) { return $false }
    try {
        $manifest = Get-Content -LiteralPath (Join-Path $Directory '.codex-plugin\plugin.json') -Raw -Encoding UTF8 | ConvertFrom-Json
        return ($manifest.name -eq 'codex-monitor-hud' -and $manifest.version -match $Pattern)
    } catch { return $false }
}
if ((Test-Path -LiteralPath $plugin) -and -not (Test-HudFolder $plugin '^4\.\d+\.\d+([.-][a-zA-Z0-9.]+)?$')) {
    throw "Expected an Agent Monitor HUD 4.x installation at $plugin. Nothing was changed."
}
if ((Test-Path -LiteralPath $cacheRoot) -and ((Get-Item -LiteralPath $cacheRoot -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "Refusing a redirected plugin cache at $cacheRoot."
}

if (Test-Path -LiteralPath $marketplacePath) {
    $marketplace = Get-Content -LiteralPath $marketplacePath -Raw -Encoding UTF8 | ConvertFrom-Json
    $marketplace.plugins = @($marketplace.plugins | Where-Object { $_.name -ne $pluginName })
}
if (-not $sandbox) {
    Get-Process AgentMonitorHUD -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path.StartsWith($plugin + '\', [StringComparison]::OrdinalIgnoreCase) -or $_.Path.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase)) } |
        ForEach-Object { $_.CloseMainWindow() | Out-Null; if (-not $_.WaitForExit(1500)) { $_ | Stop-Process -Force } }
}
Start-Sleep -Milliseconds 300

if (Test-Path -LiteralPath $plugin) { Remove-Item -LiteralPath $plugin -Recurse -Force }
if (Test-Path -LiteralPath $cacheRoot) {
    foreach ($dir in Get-ChildItem -LiteralPath $cacheRoot -Directory -Force) {
        if ($dir.Parent.FullName -eq $cacheRoot -and $dir.Name -match '^[34]\.\d+\.\d+$' -and
            (Test-HudFolder $dir.FullName '^4\.')) {
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force
        }
    }
    if (-not (Get-ChildItem -LiteralPath $cacheRoot -Force)) { Remove-Item -LiteralPath $cacheRoot }
}
if ($marketplace) {
    $temporary = "$marketplacePath.$([Guid]::NewGuid().ToString('N')).tmp"
    try {
        [IO.File]::WriteAllText($temporary, ($marketplace | ConvertTo-Json -Depth 100), (New-Object Text.UTF8Encoding $false))
        Move-Item -LiteralPath $temporary -Destination $marketplacePath -Force
    } finally {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
}
Remove-Item -LiteralPath (Join-Path $desktopDir 'Agent Monitor HUD Settings.lnk') -ErrorAction SilentlyContinue
$startFolder = Join-Path $programsDir 'Agent Monitor HUD'
if (Test-Path -LiteralPath $startFolder) {
    Remove-Item -LiteralPath (Join-Path $startFolder 'Agent Monitor HUD Settings.lnk') -ErrorAction SilentlyContinue
    if (-not (Get-ChildItem -LiteralPath $startFolder -Force)) { Remove-Item -LiteralPath $startFolder }
}

$state = Join-Path $env:LOCALAPPDATA 'CodexMonitorHUD'
if ($RemoveSettings -and (Test-Path $state)) {
    if ((Get-Item -LiteralPath $state -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing a redirected settings directory." }
    Remove-Item -LiteralPath $state -Recurse -Force
    Write-Output "Removed settings at $state"
} else {
    Write-Output "Settings kept at $state"
}
Write-Output 'Agent Monitor HUD was uninstalled.'
