# Agent Monitor HUD

> [简体中文](README.zh-CN.md) · Windows x64 · [MITNC-1.0](LICENSE) · formerly **Codex Monitor HUD**

A small, always-on-top overlay that shows what your coding agents are doing right now — **Codex**,
**DeepSeek Harness** and **Google Antigravity** — with token usage, context, task state and available
account readings, using local metadata and optional official account queries.

![Main bubble with activity rhythm and quota groups](docs/images/hud-rhythm-dark.png)

> **4.0 is a complete rewrite.** The 3.x C#/WPF app (plus a bundled .NET runtime and a Node.js MCP
> host) was rewritten from scratch as one native Rust executable. The look, settings and plugin id stay the same.

The HUD, settings and MCP server use the same native executable. There is no
bundled .NET runtime, Node.js host or WebView. See [the architecture](docs/ARCHITECTURE.md).

### Measured improvements

Migration measurements on the same Windows desktop:

| | 3.3.0 | 4.0.0 | Improvement |
| --- | --- | --- | --- |
| HUD private memory | ≈ 176 MiB | ≈ 12–13 MiB | **≈ 93% less** |
| HUD working set | ≈ 177 MiB | ≈ 30 MiB | **≈ 83% less** |
| App/runtime payload | ≈ 178 MB installed | ≈ 3.77 MB unpacked, including docs and screenshots | **≈ 98% smaller** |
| Recorded idle CPU | — | ≈ 0.2% of one logical core | |

The native executable is **2.38 MB**; the complete ZIP download is **1.49 MB**. Memory/CPU figures
were recorded during the October 24–25 migration; sizes come from the published v4.0.0 archive.
Memory rows cover the HUD process, excluding MCP helpers and agent applications.
[Measurement scope and exact sizes →](docs/PERFORMANCE.md)

## What it watches

| Agent | Surfaces | Plan / balance |
| --- | --- | --- |
| **Codex** | Desktop, VS Code, CLI, optional isolated DeepSeek CLI profile | Reported allowance periods, credits and personal spending limits when available |
| **DeepSeek Harness** | Desktop | API balance (optional, needs your API key) |
| **Google Antigravity** | Antigravity 2 desktop app, local conversations | Available Gemini 5-hour and weekly windows |

Every task carries a badge for its source.

## What you see

**Main bubble** — choose what leads:

- **Metrics**: cached / uncached input, output, call total, cost estimate.
- **Rhythm**: a sparkline of tokens per minute over the last 15/30/60 minutes, plus today's total
  and estimated cost.
- **None**: just status and quotas.

Followed by a compact task status (`2 tasks · 1 running · 1 waiting`) and quota groups: one small
meter per agent and window, turning amber and red as they run low. When a task needs your reply
or approval, a **waiting badge** lights up at the front.

![Waiting badge](docs/images/hud-waiting.png)

**Task list** — expand the bubble into stable numbered rows with model, context use, cache hit
rate and lifecycle state. Rows can be split into independent bubbles, opened in Codex, or
dismissed.

![Task list](docs/images/hud-list-dark.png)

**Notices** — agents can (with your opt-in) put a short, source-labelled notice on their task while
they keep working, through the bundled MCP tools.

**Drag the bubble's bottom-right corner** to loosen its spacing. Type never scales and the bubble
always stays one strip; double-click the grip to go back to tight.

## Settings

Six pages: General, Appearance (10 themes, type, opacity, colors), Main Bubble, Tasks, Alerts and
Agents. Changes preview live.

![Settings — Main Bubble](docs/images/settings-main-en.png)

### DeepSeek balance (optional)

Settings → **Agents** → *DeepSeek API key*: paste your key and press **Save**. It is encrypted with
Windows DPAPI for your account, kept out of `settings.json`, never shown again (only the last four
characters), and sent only to `api.deepseek.com/user/balance`. **Remove** deletes it.

## Install

1. Download `AgentMonitorHUD-windows-x64.zip` and `SHA256SUMS.txt` from the
   [latest release](https://github.com/LH-03/agent-monitor-hud/releases/latest).
2. Check the hash and extract:

   ```powershell
   (Get-FileHash .\AgentMonitorHUD-windows-x64.zip -Algorithm SHA256).Hash
   Expand-Archive .\AgentMonitorHUD-windows-x64.zip -DestinationPath .\AgentMonitorHUD
   ```

3. Run the installer (no administrator rights needed):

   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File .\AgentMonitorHUD\scripts\install.ps1
   ```

It installs to `~/plugins/codex-monitor-hud`, creates *Agent Monitor HUD Settings* shortcuts on the
desktop and Start menu, and registers the plugin for Codex.

Or hand the repository URL to Codex and say **"install this for me"**; the agent
procedure is in [INSTALL_WITH_AGENT.md](INSTALL_WITH_AGENT.md).

**Upgrading from 4.0–4.2**: Run the previous HUD version's uninstaller before installing 4.3 or later if you used its legacy third-party integration. The old uninstaller unregisters that integration and keeps HUD settings by default.

**Upgrading from 3.x** is automatic: your settings carry over, and the whole 3.x plugin folder is
kept as `~/plugins/.codex-monitor-hud-rollback-<version>`. To go back:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File $HOME\plugins\codex-monitor-hud\scripts\rollback.ps1
```

**Uninstall** (settings are kept unless you add `-RemoveSettings`):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File $HOME\plugins\codex-monitor-hud\scripts\uninstall.ps1
```

## Everyday controls

- Click the count pill to expand or collapse the task list.
- Drag the HUD anywhere; double-click it (or use the shortcut / tray icon) to open Settings.
- Detach one task, or **Split all**, from the HUD or the tray menu.
- If you enable mouse click-through, turn it off from the tray menu or ask your agent.

## Privacy

Task data stays on your machine: the HUD displays counters and metadata, never prompt or reply
contents. Optional account reads use only the official providers: a saved DeepSeek key queries
its balance. See [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md).

## Build from source

Requires Rust (pinned in `rust-toolchain.toml`) and the MSVC x64 build tools.

```powershell
cargo build --release
cargo test
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\install.ps1
```

`AgentMonitorHUD.exe render-preview <dir>` renders the HUD and settings to PNGs without touching
your real state, which is how the screenshots here were made.

## Project status

Unofficial and independent; not affiliated with or endorsed by OpenAI or DeepSeek.
Cost figures are API-list-price estimates, not your subscription bill. Windows x64 only.

The 3.x history remains in this repository.

The project is distributed under [MITNC-1.0](LICENSE), a source-available license. Versions previously published under MIT remain available under that license. See [LICENSE-MIT-PRIOR](LICENSE-MIT-PRIOR), [third-party notices](THIRD-PARTY-NOTICES.txt), and [application identity marks](THIRD-PARTY-ICONS.md) for material with separate terms.
