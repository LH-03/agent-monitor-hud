# Privacy

Agent Monitor HUD is local-first. It has no telemetry, no account and no server of its own.

## Data read

Only the bounded metadata needed to show what is running now:

- **Codex** uses the default and optional DeepSeek profile directories. The HUD extracts
  usage counters, quota periods, lifecycle and tool timing, model labels, workspace names,
  session titles and IDs. The HUD opens the local thread index read-only for discovery,
  archive status and parent/child links. If the log lacks a model name, the HUD can show
  the model from the index. This fallback never determines cost estimates.
  For a scheduled sleep, the HUD matches the tool call ID to its completion and uses the
  start time and requested duration to display a countdown. The call ID stays in memory.
  A file-change notification for `auth.json` invalidates old allowance data. The HUD never
  opens that file.
- **DeepSeek Harness** (`~/.dsh`): its session projection cache (title, model, token usage,
  context pressure, turn and question state). The compressed conversation log is never opened.
- **Google Antigravity 2** (`~/.gemini/antigravity`): read-only conversation SQLite metadata
  (title, workspace, model, status, cached and uncached input, output, and model timing). The
  HUD does not open account files or select conversation payloads, search indexes or tool output.

Prompts, replies, tool output and attachments are never read for display, stored, or sent
anywhere. Task monitoring does not read account credentials.

## Data stored

The HUD stores settings, a diagnostic log and a task registry under
`%LOCALAPPDATA%\CodexMonitorHUD`. The registry includes the HUD process identity, heartbeat,
task numbers, workspace leaf names, client and status labels, and the Codex handoff advisory.
The advisory can include allowance percentages and your configured instructions. Keep secrets
out of those instructions. Opt-in notices pass through a local file queue.

The ledger keeps minute totals and conversation counters across the local midnight boundary.
Price checkpoints retain usage counters, estimates and timestamps for up to 30 days of active
updates. Conversation IDs identify these entries. Older checkpoints or records without an ID
can include a local log path.

If you enter a DeepSeek API key, it is encrypted with Windows DPAPI for your user account and
stored in `secrets\` — not in `settings.json`, logs, previews or the clipboard. Removing it in
Settings deletes the file.

## Network

- Optional: with a DeepSeek API key saved, the HUD calls `https://api.deepseek.com/user/balance`
  to show your balance. Nothing else is sent, and no request is made without a key.
- The signed-in local Codex client supplies allowance windows, reset times and available
  credit or spending information. The HUD does not save the full account response.
- Antigravity allowance: the HUD requests Gemini's 5-hour and weekly percentages from the running
  desktop app via `127.0.0.1`. The daemon's local request header is used in memory. HUD handles no
  Google account credentials and stores no Antigravity allowance response.
## Sharing

Do not attach local logs, session files, databases, settings or keys when reporting a bug. A
screenshot or a `render-preview` image is usually enough.
