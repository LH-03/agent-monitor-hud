# Changelog

## 4.7.2 - License update

- Adopt MITNC-1.0 for the project's own work and update the repository, plugin metadata and distribution package.
- Preserve the previous MIT license and the separate third-party license and trademark notices.

## 4.7.1 - Codex Persistent mode sleep tracking

- Show a countdown for each scheduled sleep. Detect early wake-ups and recover pending timers when the HUD restarts or monitoring resumes.
- Show running and sleeping tasks separately. If a parent sleeps while a worker runs, keep the task active and show the parent's countdown.
- When two or more tasks are all sleeping, fold them into one strip with the next wake-up. Inspect the list with the arrow. Restore the previous layout and detached windows on wake-up or an alert.
- Keep countdown digits at a fixed width. Show zero TPS during sleep and resume speed tracking on the completion event even if the tool output arrives later.

## 4.7.0 - HUD motion and Codex model tracking

- Expand or collapse the task list from its current position, even when you click again mid-transition. Keep task actions aligned with the rows on screen.
- Add subtle edge lighting, hover and press feedback, and a usage line inside the context badge. Keep the existing layout, text sizes and button targets.
- Animate switches, selectors, menus and quiet mode. The HUD respects the Windows animation preference and the **Interface transitions** setting.
- Recover missing model names in long Codex conversations. Show the latest model after a switch while keeping earlier usage priced at the model that produced it.
- Keep model, TPS and cache hit rate in a consistent order. Exclude responses from other threads when reading a forked conversation.

## 4.6.0 - Quota periods, task discovery and usage tracking

- Show Codex quota periods as reported by the account, including single and nonstandard windows. Display credits, personal spending limits and reset credits separately when available. Clear expired readings and previous account data.
- Detect Codex threads created on behalf of the user. Keep internal workers out of the task limit, recover partial log records and rescan after monitoring resumes. Improve discovery of the native Codex CLI on Windows.
- Refresh archived and restored DeepSeek Harness tasks, keep CNY and USD balances separate and ignore outdated balance replies. Pick up revised usage records in Antigravity.
- Correct daily totals across midnight and revise cost estimates when cache counts arrive late. Add DeepSeek V4.1 Flash 1214 and update peak pricing dates for 2027.
- Keep Settings and its menus within the monitor work area, smooth out interrupted animations and refill available slots for separate bubbles.
- Reject stale task notifications, report failed deliveries and protect existing settings and unrelated plugin files during installation, rollback and removal.

## 4.5.0 - Quota accuracy and task activity

- Show only the quota windows in the latest Codex account reading. A weekly-only plan now clears the previous 5-hour reading in the HUD, Settings and allowance guard.
- Keep Codex and Antigravity parent tasks active while their subagents work. Filter out archived sessions and prevent settings changes from reviving finished Codex tasks.
- Ask the Antigravity desktop app to refresh Gemini quota about every 8 seconds during active tasks.
- Add GPT-6.3 Astra API estimates, including separate cache rates and long-context pricing. Update GPT-5.6 Sol rates.

## 4.4.0 - Google Antigravity desktop

- Monitor local Antigravity 2 desktop conversations, including task status, context pressure, cached input, fresh input, output and sampled model throughput.
- Show Gemini 5-hour and weekly quota from the running desktop app. The main bubble shows quota during active Antigravity tasks, and Settings shows the latest available reading.
- Show workspace folder names and omit thinking-level suffixes from model names.

## 4.3.0 - Codex and DeepSeek Harness

- Focus task monitoring, account readings and notifications on Codex and DeepSeek Harness.
- Simplify setup and refresh the settings and task previews.

## 4.2.1 - GPT-6.2 pricing

- Add Standard API rates for GPT-6.2 Astra and Sol, including long-context
  pricing and separate rates for fresh input, cache reads and cache writes.
- Recover cost estimates for sessions saved before their model had a price.
- Verify the response TPS calculation against GPT-6.2 Sol session metadata.

## 4.2.0 - Response timing, account refresh and cache-aware pricing

- Fix inflated Codex TPS by timing each response from a turn/tool-return boundary
  to its own usage record instead of summing short visible-summary durations.
  Include first-token wait; exclude observed tool execution and user pauses.
  Deduplicate usage feeds and leave missing timing unavailable. This measures
  response throughput, not pure decoding speed.
- Discover newly created and moved session directories promptly, recover sessions
  adopted during a partial header write, and refresh indexed activity more often.
- Use consistent continuous corners for fills, borders, shadows and transition
  masks; honor configured radii across surfaces and soften the resize grip.

## 4.1.0 - TPS accuracy and DeepSeek session statistics

- Show DeepSeek Harness's own whole-session TPS with the same rounding as its
  interface, including during tool calls and after model switches. Updates
  follow its local projection checkpoints.
- Improve Codex TPS estimates by merging overlapping model-output windows and
  including the time spent generating tool-call arguments, without counting
  tool execution.
- Clarify the different source calculations and show unavailable values when
  the necessary data is missing. These readings are not token-by-token speed.

## 4.0.2 - Source icons, usage and window fixes

- Use official source marks for Codex Desktop, VS Code and DeepSeek Harness.
- Refresh available Codex and DeepSeek account data more promptly; show
  quota groups only for sources with active tasks.
- Add a sampled TPS indicator to task lists and detached bubbles. Tool calls and
  inactive tasks show zero; unavailable timing remains unavailable.
- Add a choice of quota presentation, correct opacity and layered fade behaviour,
  and refine main-bubble labels.
- Keep the HUD above ordinary windows and route task-row double-clicks to the
  corresponding Codex Desktop task when available.
- Update the API price catalog, including GPT-6.1 Terra and DeepSeek time-based
  rates. Estimates are not subscription charges.

## 4.0.1 - Settings, account refresh and layout polish

- Fix DeepSeek balance updates remaining stuck in an already-open settings window.
  Show Codex 5-hour and weekly allowance in settings using the shared account readings.
- Add native previews for the main bubble, task list, detached bubbles, quiet indicators
  and messages, including local animation replay.
- Clarify settings labels and scope, preserve pending edits when closing settings, and
  fix display-mode overrides and detached-bubble limits.
- Rework all three density presets around consistent padding and gaps. Keep typography,
  identity lines and displayed fields unchanged across presets; align list columns by
  measured content and simplify badge and button chrome.
- Use a small quiet indicator with smooth, reversible native collapse/expand transitions.
- Fix context reminder targets and preserve reminder progress through appearance changes.

## 4.0.0 - Agent Monitor HUD: native Rust rewrite

- One native executable replaces the WPF app, its bundled .NET runtime and the Node.js MCP
  host. Settings and the MCP server are native executable modes.
- Migration measurements record about 93% lower resident HUD private memory and 83% lower working
  set. The complete release payload is about 98% smaller; see [performance details](docs/PERFORMANCE.md).
- Add DeepSeek Harness desktop monitoring and optional API balance.
- Main bubble: choose what leads (metrics, an activity-rhythm sparkline with today's total, or
  nothing), a compact task status, per-agent quota meters that warn when low, and a waiting badge.
  Dragging the corner loosens spacing within limits; type never scales.
- Settings redesigned with a sidebar and six pages (General, Appearance, Main Bubble, Tasks,
  Alerts, Agents).
- Softer attention glow on list rows; the task list sizes to its content.
- Updated task retention and watcher-driven incremental reads; stale MCP hosts are cleaned up.
- Settings now opens in the HUD process, and the color picker uses native HSV controls.
- Same settings folder (`%LOCALAPPDATA%\CodexMonitorHUD`), plugin id and themes. Installing over
  3.x keeps the whole old plugin folder for `scripts\rollback.ps1`; `scripts\uninstall.ps1` is new.
- The MCP server is now registered as `agent-monitor-hud`.

## 3.x and earlier

The Codex Monitor HUD changelog (1.0.0 – 3.3.0) is in this repository's history: see
[`CHANGELOG.md` at v3.3.0](https://github.com/LH-03/agent-monitor-hud/blob/v3.3.0/CHANGELOG.md).
