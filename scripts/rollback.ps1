# Restores the 3.x plugin, Codex cache and settings shortcuts. The HUD settings
# directory is shared by both versions.
param(
    # The 3.x version to restore; read from the install when omitted.
    [string]$Version
)
$ErrorActionPreference = 'Stop'
$plugins = Join-Path $HOME 'plugins'
$plugin = Join-Path $plugins 'codex-monitor-hud'
$cacheRoot = Join-Path $HOME '.codex\plugins\cache\local\codex-monitor-hud'
# CODEX_MONITOR_HUD_INSTALL_SANDBOX keeps shortcuts under $HOME (install tests).
$sandbox = [bool]$env:CODEX_MONITOR_HUD_INSTALL_SANDBOX
$desktopDir = if ($sandbox) { Join-Path $HOME 'Desktop' } else { [Environment]::GetFolderPath('Desktop') }
$programsDir = if ($sandbox) { Join-Path $HOME 'Programs' } else { [Environment]::GetFolderPath('Programs') }
$desktopLnk = Join-Path $desktopDir 'Codex Monitor HUD Settings.lnk'
$startLnk = Join-Path $programsDir 'Codex Monitor HUD\Open Monitor HUD Settings.lnk'
$newDesktopLnk = Join-Path $desktopDir 'Agent Monitor HUD Settings.lnk'
$newStartFolder = Join-Path $programsDir 'Agent Monitor HUD'

if (-not $Version) {
    $marker = Join-Path $plugin '.rollback-version'
    if (Test-Path $marker) {
        $Version = (Get-Content -Raw $marker).Trim()
    } else {
        $found = Get-ChildItem $plugins -Directory -Filter '.codex-monitor-hud-rollback-3.*' -Force -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($found) { $Version = $found.Name.Substring('.codex-monitor-hud-rollback-'.Length) }
    }
}
if (-not $Version) { throw 'No 3.x rollback copy was found; nothing was changed.' }
if ($Version -notmatch '^3\.\d+\.\d+([.-][a-zA-Z0-9.]+)?$') { throw 'Expected a 3.x version number.' }
$rollback = Join-Path $plugins ".codex-monitor-hud-rollback-$Version"
$backup = Join-Path $rollback '_native-install-backup'
if (-not (Test-Path (Join-Path $rollback '.codex-plugin\plugin.json'))) { throw "No $Version rollback copy at $rollback; nothing was changed." }

# Run from a temporary copy: this script may live inside the folder being replaced.
if ($PSCommandPath -and -not $PSCommandPath.StartsWith($env:TEMP, [StringComparison]::OrdinalIgnoreCase)) {
    $copy = Join-Path $env:TEMP ("agent-monitor-hud-rollback-" + [Guid]::NewGuid().ToString("N") + ".ps1")
    try {
        Copy-Item -LiteralPath $PSCommandPath -Destination $copy
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $copy -Version $Version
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

if (-not (Test-HudFolder $rollback ('^' + [Regex]::Escape($Version) + '$'))) { throw 'Invalid HUD rollback manifest.' }
$cache = Join-Path $cacheRoot $Version
if ((Test-Path -LiteralPath $cache) -and -not (Test-HudFolder $cache '^[34]\.')) {
    throw "Refusing to overwrite another cached plugin at $cache."
}
if (-not $sandbox) {
    Get-Process CodexMonitorHUD, AgentMonitorHUD -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path.StartsWith($plugin + '\', [StringComparison]::OrdinalIgnoreCase) -or $_.Path.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase)) } |
        ForEach-Object { $_.CloseMainWindow() | Out-Null; if (-not $_.WaitForExit(1500)) { $_ | Stop-Process -Force } }
}
Start-Sleep -Milliseconds 300

$batch = [Guid]::NewGuid().ToString('N')
$previous = Join-Path $plugins ".codex-monitor-hud-before-rollback-$batch"
$keepBackup = Join-Path $plugins ".codex-monitor-hud-native-install-backup-$batch"
$oldCache = Join-Path $cacheRoot ".hud-previous-$batch"
$stage = Join-Path $cacheRoot ".hud-stage-$batch"
$installed = $false
$cached = $false
try {
    if (Test-Path -LiteralPath $cacheRoot) {
        & robocopy.exe $rollback $stage /E /XJ /XD _native-install-backup /NFL /NDL /NJH /NJS /NP /R:1 /W:1 | Out-Null
        if ($LASTEXITCODE -gt 7 -or -not (Test-HudFolder $stage '^3\.')) { throw 'Could not prepare the 3.x plugin cache.' }
    }
    if (Test-Path -LiteralPath $plugin) { [IO.Directory]::Move($plugin, $previous) }
    if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup, $keepBackup) }
    [IO.Directory]::Move($rollback, $plugin)
    $installed = $true
    if (Test-Path -LiteralPath $stage) {
        if (Test-Path -LiteralPath $cache) { [IO.Directory]::Move($cache, $oldCache) }
        [IO.Directory]::Move($stage, $cache)
        $cached = $true
    }
} catch {
    if ($cached) { [IO.Directory]::Move($cache, $stage) }
    if (Test-Path -LiteralPath $oldCache) { [IO.Directory]::Move($oldCache, $cache) }
    if ($installed) { [IO.Directory]::Move($plugin, $rollback) }
    if (Test-Path -LiteralPath $keepBackup) { [IO.Directory]::Move($keepBackup, $backup) }
    if (Test-Path -LiteralPath $previous) { [IO.Directory]::Move($previous, $plugin) }
    throw
} finally {
    if ((Test-Path -LiteralPath $stage) -and (Split-Path -Parent $stage) -eq $cacheRoot) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
if ((Test-HudFolder $previous '^4\.') -and (Split-Path -Parent $previous) -eq $plugins) {
    Remove-Item -LiteralPath $previous -Recurse -Force
}
if ((Test-HudFolder $oldCache '^[34]\.') -and (Split-Path -Parent $oldCache) -eq $cacheRoot) {
    Remove-Item -LiteralPath $oldCache -Recurse -Force
}
if (Test-Path -LiteralPath $cacheRoot) {
    foreach ($dir in Get-ChildItem -LiteralPath $cacheRoot -Directory -Force) {
        if ($dir.Parent.FullName -eq $cacheRoot -and $dir.Name -match '^[34]\.\d+\.\d+$' -and
            (Test-HudFolder $dir.FullName '^4\.')) {
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force
        }
    }
}

Remove-Item -LiteralPath $newDesktopLnk -ErrorAction SilentlyContinue
if (Test-Path -LiteralPath $newStartFolder) {
    Remove-Item -LiteralPath (Join-Path $newStartFolder 'Agent Monitor HUD Settings.lnk') -ErrorAction SilentlyContinue
    if (-not (Get-ChildItem -LiteralPath $newStartFolder -Force)) { Remove-Item -LiteralPath $newStartFolder }
}
$shortcuts = Join-Path $keepBackup 'shortcuts'
if (Test-Path (Join-Path $shortcuts 'desktop.lnk')) { Copy-Item (Join-Path $shortcuts 'desktop.lnk') $desktopLnk -Force }
if (Test-Path (Join-Path $shortcuts 'startmenu.lnk')) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $startLnk) | Out-Null
    Copy-Item (Join-Path $shortcuts 'startmenu.lnk') $startLnk -Force
}

Write-Output "Restored $Version at $plugin. Restart Codex to reload the plugin."
if (Test-Path $keepBackup) { Write-Output "Backups of the 4.x install remain in $keepBackup." }
