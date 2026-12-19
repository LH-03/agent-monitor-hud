# Installs or upgrades Agent Monitor HUD 4.x (formerly Codex Monitor HUD) for
# the current user. No administrator rights are needed.
#
# Works from an extracted release ZIP (bin\AgentMonitorHUD.exe next to the
# plugin files) or from a source checkout after `cargo build --release`.
#
#   fresh install   ~/plugins/codex-monitor-hud is created
#   from 3.x        the old plugin folder is kept whole as
#                   ~/plugins/.codex-monitor-hud-rollback-<version>, together with
#                   _native-install-backup (old shortcuts);
#                   scripts\rollback.ps1 restores it
#   from 4.x        upgraded in place
#
# Settings in %LOCALAPPDATA%\CodexMonitorHUD are shared by every version and
# never touched here.
param(
    # Path to AgentMonitorHUD.exe; found automatically when omitted.
    [string]$Exe,
    # Do not start the HUD after installing.
    [switch]$NoStart
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$pluginName = 'codex-monitor-hud'

# Release ZIP: the plugin files sit next to scripts\. Source checkout: package\.
$releaseLayout = Test-Path (Join-Path $root '.codex-plugin\plugin.json')
$packageDir = if ($releaseLayout) { $root } else { Join-Path $root 'package' }
if (-not $Exe) {
    $candidates = @(
        (Join-Path $root 'bin\AgentMonitorHUD.exe'),
        (Join-Path $root 'target\release\AgentMonitorHUD.exe'),
        (Join-Path $root '..\.native-build\release\AgentMonitorHUD.exe')
    )
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $Exe) { throw 'AgentMonitorHUD.exe not found. Run `cargo build --release` first, or pass -Exe.' }
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path


$plugins = Join-Path $HOME 'plugins'
$plugin = Join-Path $plugins $pluginName
$cacheRoot = Join-Path $HOME ".codex\plugins\cache\local\$pluginName"
$marketplacePath = Join-Path $HOME '.agents\plugins\marketplace.json'
# CODEX_MONITOR_HUD_INSTALL_SANDBOX keeps shortcuts under $HOME (install tests).
$sandbox = [bool]$env:CODEX_MONITOR_HUD_INSTALL_SANDBOX
$desktopDir = if ($sandbox) { Join-Path $HOME 'Desktop' } else { [Environment]::GetFolderPath('Desktop') }
$programsDir = if ($sandbox) { Join-Path $HOME 'Programs' } else { [Environment]::GetFolderPath('Programs') }
# 3.x shortcut names (backed up on migration, replaced by the new names).
$desktopLnk = Join-Path $desktopDir 'Codex Monitor HUD Settings.lnk'
$startFolder = Join-Path $programsDir 'Codex Monitor HUD'
$startLnk = Join-Path $startFolder 'Open Monitor HUD Settings.lnk'
$newDesktopLnk = Join-Path $desktopDir 'Agent Monitor HUD Settings.lnk'
$newStartFolder = Join-Path $programsDir 'Agent Monitor HUD'
$newStartLnk = Join-Path $newStartFolder 'Agent Monitor HUD Settings.lnk'
$utf8 = New-Object Text.UTF8Encoding $false

function Get-HudVersion([string]$Directory) {
    if (-not (Test-Path -LiteralPath $Directory)) { return $null }
    $item = Get-Item -LiteralPath $Directory -Force
    if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular directory at $Directory."
    }
    $manifest = Join-Path $Directory '.codex-plugin\plugin.json'
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { return $null }
    $doc = Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($doc.name -ne $pluginName -or $doc.version -notmatch '^[34]\.\d+\.\d+([.-][a-zA-Z0-9.]+)?$') {
        throw "Unrecognized HUD manifest in $Directory."
    }
    return [string]$doc.version
}

function Copy-HudTree([string]$Source, [string]$Target, [switch]$Package) {
    $options = @('/E', '/XJ', '/R:1', '/W:1', '/NFL', '/NDL', '/NJH', '/NJS', '/NP')
    if ($Package) { $options += @('/XD', 'bin', 'scripts', '.git', 'target') }
    & robocopy.exe $Source $Target @options | Out-Null
    if ($LASTEXITCODE -gt 7) { throw "Could not stage HUD files at $Target." }
}

function Stop-Hud {
    if ($sandbox) { return }
    # Stop installed HUD modes before replacing their executable. Development
    # binaries and unrelated processes with the same filename are left alone.
    Get-Process CodexMonitorHUD, AgentMonitorHUD -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -and ($_.Path.StartsWith($plugin + '\', [StringComparison]::OrdinalIgnoreCase) -or $_.Path.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase))
    } |
        ForEach-Object { $_.CloseMainWindow() | Out-Null; if (-not $_.WaitForExit(1500)) { $_ | Stop-Process -Force } }
    Get-CimInstance Win32_Process -Filter "Name='dotnet.exe' OR Name='CodexMonitorHud.exe'" |
        Where-Object { $_.CommandLine -and $_.CommandLine.IndexOf((Join-Path $plugin 'runtime'), [StringComparison]::OrdinalIgnoreCase) -ge 0 } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}

function Write-Shortcut([string]$path, [string]$target) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($path)
    $link.TargetPath = $target
    $link.Arguments = '--open-settings'
    $link.WorkingDirectory = Split-Path -Parent $target
    $link.IconLocation = "$target,0"
    $link.Description = 'Agent Monitor HUD settings'
    $link.Save()
}

function Write-HudMarketplaceStage {
    # Same personal-marketplace entry 3.x used, so `codex plugin add
    # codex-monitor-hud@local` keeps working. Unrelated entries are kept.
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $marketplacePath) | Out-Null
    if (Test-Path $marketplacePath) {
        $marketplace = Get-Content -Raw -Encoding UTF8 $marketplacePath | ConvertFrom-Json
    } else {
        $marketplace = [pscustomobject]@{ name = 'personal'; interface = [pscustomobject]@{ displayName = 'Personal' }; plugins = @() }
    }
    $entry = [pscustomobject]@{
        name = $pluginName
        source = [pscustomobject]@{ source = 'local'; path = "./plugins/$pluginName" }
        policy = [pscustomobject]@{ installation = 'AVAILABLE'; authentication = 'ON_INSTALL' }
        category = 'Productivity'
    }
    $marketplace.plugins = @(@($marketplace.plugins | Where-Object { $_.name -ne $pluginName }) + $entry)
    [IO.File]::WriteAllText($temporary, ($marketplace | ConvertTo-Json -Depth 100), $utf8)
}

$newVersion = Get-HudVersion $packageDir
if (-not $newVersion -or -not $newVersion.StartsWith('4.')) { throw 'Missing or invalid HUD package.' }
$current = Get-HudVersion $plugin
if ((Test-Path -LiteralPath $plugin) -and -not $current) {
    throw "No HUD manifest in $plugin. Nothing was changed."
}
$migration = $current -and $current.StartsWith('3.')
$rollback = if ($migration) { Join-Path $plugins ".codex-monitor-hud-rollback-$current" } else { $null }
if ($migration -and (Test-Path -LiteralPath $rollback)) {
    throw "A rollback copy already exists at $rollback. Nothing was changed."
}
foreach ($file in 'install.ps1','rollback.ps1','uninstall.ps1') {
    if (-not (Test-Path -LiteralPath (Join-Path $PSScriptRoot $file) -PathType Leaf)) {
        throw "Incomplete installation package: $file is missing."
    }
}
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw 'Missing HUD executable.' }

# Stage the complete plugin, owned cache copies and marketplace document
# before stopping any process. Every swap has a same-volume undo directory.
$mode = if ($migration) { "migration from $current" } elseif ($current) { "upgrade from $current" } else { 'fresh install' }
Write-Output "Agent Monitor HUD $newVersion ($mode)"
$batch = [Guid]::NewGuid().ToString('N')
$temporary = "$marketplacePath.$batch.tmp"
$exeInstalled = Join-Path $plugin 'bin\AgentMonitorHUD.exe'
$targets = @($plugin)
if ((Test-Path -LiteralPath $cacheRoot) -or (Test-Path -LiteralPath (Join-Path $HOME '.codex'))) {
    if ((Test-Path -LiteralPath $cacheRoot) -and ((Get-Item -LiteralPath $cacheRoot -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing a redirected plugin cache at $cacheRoot."
    }
    $targets += Join-Path $cacheRoot $newVersion
    if (Test-Path -LiteralPath $cacheRoot) {
        foreach ($dir in Get-ChildItem -LiteralPath $cacheRoot -Directory) {
            if ($dir.Name -eq $newVersion -or $dir.Name -notmatch '^[34]\.\d+\.\d+$') { continue }
            if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
            try { $owned = Get-HudVersion $dir.FullName } catch { continue }
            if ($owned) { $targets += $dir.FullName }
        }
    }
}

$changes = @()
$committed = $false
try {
    Write-HudMarketplaceStage
    foreach ($target in $targets) {
        $oldVersion = Get-HudVersion $target
        if (-not $oldVersion -and (Test-Path -LiteralPath $target)) {
            throw "Refusing to replace a directory without a HUD manifest at $target."
        }
        $parent = Split-Path -Parent $target
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
        $stage = Join-Path $parent ".hud-stage-$batch-$($changes.Count)"
        $undo = Join-Path $parent ".hud-previous-$batch-$($changes.Count)"
        if ($migration -and $target -eq $plugin) { $undo = $rollback }
        $change = [pscustomobject]@{ Target=$target; Stage=$stage; Undo=$undo; Moved=$false; Installed=$false }
        New-Item -ItemType Directory -Path $stage | Out-Null
        $changes += $change
        if ($target -eq $plugin) {
            Copy-HudTree $packageDir $stage -Package
            New-Item -ItemType Directory -Force -Path (Join-Path $stage 'bin'), (Join-Path $stage 'scripts') | Out-Null
            Copy-Item -LiteralPath $Exe -Destination (Join-Path $stage 'bin\AgentMonitorHUD.exe')
            foreach ($file in 'install.ps1', 'rollback.ps1', 'uninstall.ps1') {
                Copy-Item -LiteralPath (Join-Path $PSScriptRoot $file) -Destination (Join-Path $stage 'scripts')
            }
            $mcp = [ordered]@{ mcpServers = [ordered]@{ 'agent-monitor-hud' = [ordered]@{ command = $exeInstalled; args = @('mcp') } } }
            [IO.File]::WriteAllText((Join-Path $stage '.mcp.json'), ($mcp | ConvertTo-Json -Depth 5), $utf8)
            if ($migration) { [IO.File]::WriteAllText((Join-Path $stage '.rollback-version'), $current, $utf8) }
            elseif (Test-Path -LiteralPath (Join-Path $plugin '.rollback-version')) {
                Copy-Item -LiteralPath (Join-Path $plugin '.rollback-version') -Destination $stage
            }
        } else {
            Copy-HudTree $changes[0].Stage $stage
        }
        if ((Get-HudVersion $stage) -ne $newVersion -or -not (Test-Path -LiteralPath (Join-Path $stage 'bin\AgentMonitorHUD.exe'))) {
            throw "Incomplete staged HUD at $stage."
        }
    }

    Stop-Hud
    foreach ($change in $changes) {
        if (Test-Path -LiteralPath $change.Target) {
            [IO.Directory]::Move($change.Target, $change.Undo)
            $change.Moved = $true
        }
        [IO.Directory]::Move($change.Stage, $change.Target)
        $change.Installed = $true
    }
    if ($migration) {
        $backup = Join-Path $rollback '_native-install-backup'
        $shortcuts = Join-Path $backup 'shortcuts'
        New-Item -ItemType Directory -Force -Path $shortcuts | Out-Null
        if (Test-Path -LiteralPath $desktopLnk) { Copy-Item -LiteralPath $desktopLnk -Destination (Join-Path $shortcuts 'desktop.lnk') }
        if (Test-Path -LiteralPath $startLnk) { Copy-Item -LiteralPath $startLnk -Destination (Join-Path $shortcuts 'startmenu.lnk') }
        Copy-Item -LiteralPath (Join-Path $plugin 'scripts\rollback.ps1') -Destination (Join-Path $backup "rollback-to-$current.ps1")
    }
    Move-Item -LiteralPath $temporary -Destination $marketplacePath -Force
    $committed = $true
} finally {
    if (-not $committed) {
        [array]::Reverse($changes)
        foreach ($change in $changes) {
            if ($change.Installed) { [IO.Directory]::Move($change.Target, $change.Stage) }
            if ($change.Moved) { [IO.Directory]::Move($change.Undo, $change.Target) }
        }
    }
    foreach ($change in $changes) {
        $cleanup = if ($committed) { $change.Undo } else { $change.Stage }
        if ($cleanup -eq $rollback -or -not (Test-Path -LiteralPath $cleanup)) { continue }
        $item = Get-Item -LiteralPath $cleanup -Force
        if ($item.Parent.FullName -eq (Split-Path -Parent $change.Target) -and
            $item.Name -match "^\.hud-(previous|stage)-$batch-\d+$" -and
            -not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $item.FullName -Recurse -Force -ErrorAction Continue
        }
    }
    if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary -Force }
}
if ($migration) { Write-Output "Previous $current kept at $rollback" }

# Settings shortcuts open the native exe (3.x originals are in the backup).
foreach ($old in @($desktopLnk, $startLnk)) { Remove-Item $old -ErrorAction SilentlyContinue }
if ((Test-Path $startFolder) -and -not (Get-ChildItem $startFolder -Force)) { Remove-Item $startFolder }
Write-Shortcut $newDesktopLnk $exeInstalled
Write-Shortcut $newStartLnk $exeInstalled

if (-not $NoStart -and -not $sandbox) {
    Remove-Item (Join-Path $env:LOCALAPPDATA 'CodexMonitorHUD\manual-exit.signal') -ErrorAction SilentlyContinue
    Start-Process -FilePath $exeInstalled -WindowStyle Hidden
}
Write-Output "Installed Agent Monitor HUD $newVersion at $plugin"
