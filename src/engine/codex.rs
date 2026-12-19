//! Codex rollout records (`~/.codex/sessions/**/rollout-*.jsonl`): whitelisted
//! parsing of session identity, turn lifecycle, token usage and allowance.

use super::jsonl::{self, contains};
use crate::model::Snapshot;
use crate::util::fsx::leaf_name;
use crate::util::time;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const DEFAULT_PROFILE: &str = "codex";
pub const DEEPSEEK_PROFILE: &str = "deepseek";

#[derive(Clone, Debug)]
pub struct Profile {
    pub id: &'static str,
    pub sessions_root: PathBuf,
    pub index_path: PathBuf,
    pub database_path: PathBuf,
    pub default_client: &'static str,
    pub default_provider: &'static str,
}

pub fn profiles(codex_home: &Path, deepseek_home: &Path) -> Vec<Profile> {
    vec![
        Profile {
            id: DEFAULT_PROFILE,
            sessions_root: codex_home.join("sessions"),
            index_path: codex_home.join("session_index.jsonl"),
            database_path: codex_home.join("state_5.sqlite"),
            default_client: "unknown",
            default_provider: "",
        },
        Profile {
            id: DEEPSEEK_PROFILE,
            sessions_root: deepseek_home.join("sessions"),
            index_path: deepseek_home.join("session_index.jsonl"),
            database_path: deepseek_home.join("state_5.sqlite"),
            default_client: "cli",
            default_provider: "deepseek",
        },
    ]
}

#[derive(Clone, Debug, Default)]
pub struct Identity {
    pub found: bool,
    pub session_id: String,
    pub workspace: String,
    pub internal: bool,
    pub client: String,
    pub provider: String,
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn parse_identity(line: &[u8]) -> Option<Identity> {
    let prefix = &line[..line.len().min(64 * 1024)];
    if !contains(prefix, b"\"session_meta\"") {
        return None;
    }
    let root: Value = serde_json::from_slice(line).ok()?;
    if str_of(&root, "type") != "session_meta" {
        return None;
    }
    let payload = root.get("payload")?;
    let mut id = str_of(payload, "id").to_string();
    if id.trim().is_empty() {
        id = str_of(payload, "session_id").to_string();
    }
    let source = payload.get("source");
    let internal = source.and_then(Value::as_object).is_some_and(|s| s.contains_key("subagent"))
        || matches!(source.and_then(Value::as_str), Some("subagent" | "guardian_review"));
    let source_name = source.and_then(Value::as_str).unwrap_or("");
    let originator = str_of(payload, "originator");
    let client = if originator.eq_ignore_ascii_case("codex_vscode") || originator.eq_ignore_ascii_case("Codex VS Code") {
        "vscode"
    } else if originator.eq_ignore_ascii_case("Codex Desktop") || source_name.eq_ignore_ascii_case("vscode") {
        "desktop"
    } else if originator.to_ascii_lowercase().contains("codex-tui") || source_name.eq_ignore_ascii_case("cli") {
        "cli"
    } else {
        "unknown"
    };
    let provider: String = str_of(payload, "model_provider").trim().chars().take(40).collect();
    Some(Identity {
        found: true,
        session_id: id,
        workspace: leaf_name(str_of(payload, "cwd")),
        internal,
        client: client.into(),
        provider,
    })
}

pub fn read_identity(path: &Path) -> Identity {
    use std::io::{BufRead, BufReader, Read};
    let Ok(file) = crate::util::fsx::open_shared(path) else { return Identity::default() };
    // Most files start with a short header. Stop at that newline instead of
    // allocating and feeding the first MiB of every rollout on discovery.
    let mut reader = BufReader::new(file.take(jsonl::MAX_RECORD_BYTES as u64));
    let mut line = Vec::new();
    for _ in 0..64 {
        line.clear();
        if reader.read_until(b'\n', &mut line).is_err() || !line.ends_with(b"\n") { break; }
        if let Some(identity) = parse_identity(&line) { return identity; }
    }
    Identity::default()
}

/// An open worker keeps the parent active unless the worker itself is
/// sleeping. A sleeping worker can resume before the original turn boundary
/// comes back into range, so also recognize the corresponding wake event.
pub(super) fn worker_turn(path: &Path, known_open: bool, now: i64) -> std::io::Result<Option<bool>> {
    let mut open = None;
    let mut clock = super::sleep::Tail::default();
    let bound = if known_open { 512 * 1024 } else { 4 * 1024 * 1024 };
    jsonl::read_tail_reverse(path, bound, 4096, |line| {
        clock.visit(line, now);
        if clock.sleep.is_some() || clock.woke_at.is_some() {
            open = Some(clock.woke_at.is_some());
            return false;
        }
        let prefix = &line[..line.len().min(512)];
        if !contains(prefix, b"\"event_msg\"")
            || ![b"\"task_started\"".as_slice(), b"\"task_complete\"", b"\"turn_aborted\""]
                .iter().any(|kind| contains(prefix, kind))
        {
            return true;
        }
        let Ok(root) = serde_json::from_slice::<Value>(line) else { return true };
        if str_of(&root, "type") != "event_msg" {
            return true;
        }
        open = match str_of(&root["payload"], "type") {
            "task_started" => Some(true),
            "task_complete" | "turn_aborted" => Some(false),
            _ => None,
        };
        open.is_none()
    })?;
    Ok(open)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Context { model: String, workspace: String },
    Started { turn_id: String, at: i64 },
    Progress(i64),
    Completed { turn_id: String, at: i64, silent: bool },
    Aborted { at: i64 },
    Usage(Box<Usage>),
    Allowance(Allowance),
}

pub use super::quota::Allowance;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub at: i64,
    pub input: i64,
    pub cached: i64,
    pub output: i64,
    pub reasoning: i64,
    pub task_input: i64,
    pub task_cached: i64,
    pub task_output: i64,
    pub task_cache_write: i64,
    pub task_total: i64,
    pub context_window: i64,
    pub allowance: Allowance,
}

impl Usage {
    pub fn to_snapshot(&self) -> Snapshot {
        Snapshot {
            timestamp: self.at,
            input: self.input,
            cached: self.cached,
            uncached: (self.input - self.cached).max(0),
            output: self.output,
            reasoning: self.reasoning,
            task_input: self.task_input,
            task_cached: self.task_cached,
            task_uncached: (self.task_input - self.task_cached).max(0),
            task_output: self.task_output,
            task_cache_write_30m: self.task_cache_write,
            call_total: self.input + self.output,
            task_total: self.task_total,
            context_window: self.context_window,
            context_percent: if self.context_window > 0 {
                (self.input as f64 * 100.0 / self.context_window as f64).min(100.0)
            } else {
                0.0
            },
            active_tasks: 1,
            allowance_at: self.allowance.available().then_some(self.allowance.at),
            weekly_remaining: self.allowance.weekly(),
            five_hour_remaining: self.allowance.five_hour(),
            ..Default::default()
        }
    }
}

fn int(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn timestamp(root: &Value) -> Option<i64> {
    time::parse_iso(root.get("timestamp")?.as_str()?)
}

fn parse_allowance(payload: &Value, at: i64) -> Allowance {
    payload.get("rate_limits").and_then(|limits| Allowance::parse(limits, at)).unwrap_or_default()
}

fn visible_message(payload: &Value) -> bool {
    payload
        .get("last_agent_message")
        .and_then(Value::as_str)
        .is_some_and(|text| text.chars().any(|c| !c.is_whitespace()))
}

/// Native response metadata is emitted for each model call, even hours after
/// turn_context. Only token_count supplies the accounting snapshot.
#[derive(Debug, Default)]
pub(crate) struct NativeUsage {
    pub model: String,
    pub turn_id: String,
    pub response_id: String,
    pub at: Option<i64>,
    pub output: i64,
    pub total_output: Option<i64>,
}

impl NativeUsage {
    pub fn parse(root: &Value, session_id: &str) -> Option<Self> {
        let p = root.get("payload")?;
        // Forked rollouts can include a different thread's response history.
        let thread = str_of(p, "thread_id").trim();
        let owner = if thread.is_empty() { str_of(p, "session_id").trim() } else { thread };
        if !owner.is_empty() && !session_id.is_empty() && !owner.eq_ignore_ascii_case(session_id) {
            return None;
        }
        let usage = p.get("usage").filter(|v| v.is_object())?;
        Some(Self {
            model: str_of(p, "model").trim().to_owned(),
            turn_id: str_of(p, "turn_id").to_owned(),
            response_id: str_of(p, "response_id").to_owned(),
            at: timestamp(root),
            output: int(usage, "output_tokens").unwrap_or(0),
            total_output: p.get("thread_token_usage").and_then(|u| int(u, "output_tokens")),
        })
    }
}

/// Whitelisted record parser. Lines that cannot affect identity, lifecycle,
/// accounting, allowance or model/workspace are rejected before full parsing.
pub fn parse_record(line: &[u8], now: i64) -> Option<Record> {
    let prefix = &line[..line.len().min(64 * 1024)];
    let is_context = contains(prefix, b"\"turn_context\"");
    let is_event = contains(prefix, b"\"event_msg\"")
        && (contains(prefix, b"\"task_started\"")
            || contains(prefix, b"\"task_complete\"")
            || contains(prefix, b"\"item_completed\"")
            || contains(prefix, b"\"user_message\"")
            || contains(prefix, b"\"turn_aborted\"")
            || contains(prefix, b"\"token_count\""));
    if !is_context && !is_event {
        return None;
    }
    let root: Value = serde_json::from_slice(line).ok()?;
    let payload = root.get("payload")?;
    let kind = str_of(&root, "type");
    if kind == "turn_context" {
        return Some(Record::Context {
            model: str_of(payload, "model").trim().to_owned(),
            workspace: leaf_name(str_of(payload, "cwd")),
        });
    }
    if kind != "event_msg" {
        return None;
    }
    let event = str_of(payload, "type");
    match event {
        "task_started" => Some(Record::Started {
            turn_id: str_of(payload, "turn_id").to_string(),
            at: timestamp(&root).unwrap_or(now),
        }),
        "item_completed" | "user_message" => timestamp(&root).map(Record::Progress),
        "task_complete" => Some(Record::Completed {
            turn_id: str_of(payload, "turn_id").to_string(),
            at: timestamp(&root).unwrap_or(now),
            silent: !visible_message(payload),
        }),
        "turn_aborted" => Some(Record::Aborted { at: timestamp(&root).unwrap_or(now) }),
        "token_count" => {
            // A malformed timestamp must not drop otherwise valid accounting.
            let at = timestamp(&root).unwrap_or(now);
            let allowance = parse_allowance(payload, at);
            let has_allowance = allowance.available();
            let info = payload.get("info").filter(|v| v.is_object());
            let last = info.and_then(|i| i.get("last_token_usage")).filter(|v| v.is_object());
            let total = info.and_then(|i| i.get("total_token_usage")).filter(|v| v.is_object());
            let (Some(info), Some(last), Some(total)) = (info, last, total) else {
                return has_allowance.then_some(Record::Allowance(allowance));
            };
            let input = int(last, "input_tokens").unwrap_or(0);
            let cached = int(last, "cached_input_tokens").unwrap_or(0);
            let output = int(last, "output_tokens").unwrap_or(0);
            if input == 0 && output == 0 {
                return has_allowance.then_some(Record::Allowance(allowance));
            }
            Some(Record::Usage(Box::new(Usage {
                at,
                input,
                cached,
                output,
                reasoning: int(last, "reasoning_output_tokens").unwrap_or(0),
                task_input: int(total, "input_tokens").unwrap_or(input),
                task_cached: int(total, "cached_input_tokens").unwrap_or(cached),
                task_output: int(total, "output_tokens").unwrap_or(output),
                task_cache_write: int(total, "cache_write_input_tokens").unwrap_or(0),
                task_total: int(total, "total_tokens").filter(|v| *v > 0).unwrap_or_else(||
                    int(total, "input_tokens").unwrap_or(input).saturating_add(int(total, "output_tokens").unwrap_or(output))),
                context_window: int(info, "model_context_window").unwrap_or(0),
                allowance,
            })))
        }
        _ => None,
    }
}

/// Resolve the newest model preceding one position in the reverse read.
/// A response wins over older context, but never over a newer turn boundary.
#[derive(Default)]
struct ModelAt {
    response: Option<(String, String)>,
    context: String,
    closed: bool,
}

impl ModelAt {
    fn needs_response(&self) -> bool {
        !self.closed && self.response.is_none() && self.context.is_empty()
    }

    fn context(&mut self, model: &str) {
        if !self.closed && self.context.is_empty() {
            self.context = model.to_owned();
        }
    }

    fn close(&mut self, turn: &str) {
        if self.closed { return; }
        if self.response.as_ref().is_some_and(|(id, _)| !id.is_empty() && !turn.is_empty() && id != turn) {
            self.response = None;
        }
        self.closed = true;
    }

    fn resolve(self) -> String {
        self.response.map(|(_, model)| model).unwrap_or(self.context)
    }
}

/// Result of reading a rollout's bounded tail at discovery.
#[derive(Debug, Default)]
pub struct Hydration {
    pub usage: Option<Usage>,
    pub usage_model: String,
    pub model: String,
    pub workspace: String,
    /// `(status, at)` of the most recent visible lifecycle event when it ended a turn.
    pub terminal: Option<(&'static str, i64)>,
    pub turn_open: bool,
    pub active_turn: String,
    pub sleep: Option<super::sleep::Sleep>,
    pub allowance: Allowance,
    pub last_activity_at: Option<i64>,
    pub length: u64,
}

pub fn hydrate(path: &Path, now: i64, session_id: &str) -> std::io::Result<Hydration> {
    let mut h = Hydration::default();
    let mut lifecycle_seen = false;
    let mut clock = super::sleep::Tail::default();
    // A restart can land between a new model's response and its token_count.
    // Display the current model but price only the last settled usage.
    let mut current = ModelAt::default();
    let mut settled = ModelAt::default();
    h.length = jsonl::read_tail_reverse(path, 32 * 1024 * 1024, 8192, |line| {
        clock.visit(line, now);
        if (current.needs_response() || (h.usage.is_some() && settled.needs_response()))
            && contains(&line[..line.len().min(2048)], b"\"token_usage_record\"")
            && let Ok(root) = serde_json::from_slice::<Value>(line)
            && str_of(&root, "type") == "token_usage_record"
        {
            if let Some(n) = NativeUsage::parse(&root, session_id).filter(|n| !n.model.is_empty()) {
                if current.needs_response() {
                    current.response = Some((n.turn_id.clone(), n.model.clone()));
                }
                if h.usage.is_some() && settled.needs_response() {
                    settled.response = Some((n.turn_id, n.model));
                }
            }
            return true;
        }
        let Some(record) = parse_record(line, now) else { return true };
        match &record {
            Record::Started { at, turn_id } => {
                current.close(turn_id);
                if h.usage.is_some() { settled.close(turn_id); }
                if !lifecycle_seen {
                    lifecycle_seen = true;
                    h.active_turn.clone_from(turn_id);
                    h.last_activity_at.get_or_insert(*at);
                    h.turn_open = true;
                }
            }
            Record::Progress(at) => {
                h.last_activity_at.get_or_insert(*at);
            }
            Record::Completed { at, silent, .. } if !lifecycle_seen => {
                lifecycle_seen = true;
                h.terminal = Some((if *silent { "silent" } else { "completed" }, *at));
            }
            Record::Aborted { at } if !lifecycle_seen => {
                lifecycle_seen = true;
                h.terminal = Some(("aborted", *at));
            }
            Record::Context { model, workspace } => {
                current.context(model);
                if h.usage.is_some() { settled.context(model); }
                if h.workspace.is_empty() {
                    h.workspace = workspace.clone();
                }
            }
            Record::Usage(usage) => {
                if !h.allowance.available() && usage.allowance.available() {
                    h.allowance = usage.allowance;
                }
                if h.usage.is_none() {
                    h.usage = Some((**usage).clone());
                }
            }
            Record::Allowance(a) if !h.allowance.available() => h.allowance = *a,
            _ => {}
        }
        !(lifecycle_seen && h.usage.is_some() && h.allowance.available()
            && settled.closed && !h.workspace.is_empty())
    })?;
    if h.terminal.is_none() {
        if let Some(at) = clock.sleep.as_ref().map(|s| s.started).or(clock.woke_at) {
            h.last_activity_at = Some(h.last_activity_at.unwrap_or(0).max(at));
        }
        h.turn_open |= clock.sleep.is_some();
        h.sleep = clock.sleep;
    }
    h.model = current.resolve();
    h.usage_model = settled.resolve();
    Ok(h)
}

/// `rollout-<date>-<uuid>.jsonl` → `<uuid>`.
pub fn session_id_from_path(path: &Path) -> String {
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if name.len() >= 36 {
        let candidate = &name[name.len() - 36..];
        let ok = candidate.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        });
        if ok {
            return candidate.to_string();
        }
    }
    String::new()
}

/// Incremental reader of `session_index.jsonl` (official conversation titles).
#[derive(Default)]
pub struct TitleIndex {
    reader: jsonl::IncrementalReader,
    titles: std::collections::HashMap<String, String>,
    stamp: Option<crate::util::fsx::FileStamp>,
    first_hash: u64,
}

impl TitleIndex {
    pub fn title(&self, session_id: &str) -> String {
        self.titles.get(session_id).cloned().unwrap_or_default()
    }

    pub fn has_backlog(&self) -> bool {
        self.reader.has_unread
    }

    pub fn refresh(&mut self, path: &Path) -> bool {
        let Some(stamp) = crate::util::fsx::stamp(path) else { return false };
        if self.stamp == Some(stamp) && !self.reader.has_unread {
            return false;
        }
        let first_hash = first_record_hash(path);
        let identity_changed = self.reader.offset > 0
            && (self.stamp.is_some_and(|s| s.create_ms != stamp.create_ms) || (self.first_hash != 0 && first_hash != self.first_hash));
        let mut changed = false;
        if identity_changed || stamp.size < self.reader.offset {
            self.reader.reset();
            self.titles.clear();
            changed = true;
        }
        let titles = &mut self.titles;
        let _ = self.reader.read_appended(path, 4 * 1024 * 1024, |line| {
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            let id = str_of(&v, "id");
            let raw = str_of(&v, "thread_name");
            let mut title: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if id.is_empty() || title.is_empty() {
                return;
            }
            if title.chars().count() > 52 {
                title = title.chars().take(52).collect::<String>().trim_end().to_string() + "…";
            }
            if titles.get(id) != Some(&title) {
                titles.insert(id.to_string(), title);
                changed = true;
            }
        });
        self.stamp = Some(stamp);
        self.first_hash = first_hash;
        changed
    }
}

fn first_record_hash(path: &Path) -> u64 {
    use std::io::Read;
    let Ok(mut file) = crate::util::fsx::open_shared(path) else { return 0 };
    let mut buffer = [0u8; 4096];
    let read = file.read(&mut buffer).unwrap_or(0);
    let end = buffer[..read].iter().position(|b| *b == b'\n').map(|p| p + 1).unwrap_or(read);
    let mut hash: u64 = 14695981039346656037;
    for b in &buffer[..end] {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    if end == 0 { 0 } else { hash }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_count_accounting() {
        let line = br#"{"timestamp":"2026-07-17T00:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":12,"cached_input_tokens":4,"output_tokens":3,"reasoning_output_tokens":1,"total_tokens":15},"total_token_usage":{"input_tokens":12,"cached_input_tokens":4,"output_tokens":3,"reasoning_output_tokens":1,"total_tokens":15},"model_context_window":100},"rate_limits":{"limit_id":"codex","primary":{"used_percent":21.0,"window_minutes":300},"secondary":{"used_percent":4.0,"window_minutes":10080}}}}"#;
        let Some(Record::Usage(u)) = parse_record(line, 0) else { panic!() };
        let s = u.to_snapshot();
        assert_eq!((s.input, s.cached, s.uncached, s.call_total), (12, 4, 8, 15));
        assert!(s.accounting_ok());
        assert_eq!(s.five_hour_remaining, Some(79.0));
        assert_eq!(s.weekly_remaining, Some(96.0));
        let with_writes = br#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":40,"cache_write_input_tokens":30,"output_tokens":10},"total_token_usage":{"input_tokens":200,"cached_input_tokens":90,"cache_write_input_tokens":50,"output_tokens":20}}}}"#;
        let Some(Record::Usage(u)) = parse_record(with_writes, 0) else { panic!() };
        let s = u.to_snapshot();
        assert_eq!((s.input, s.cached, s.uncached, s.task_cache_write_30m), (100, 40, 60, 50));
        let reserve = br#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"gpt-reserve","primary":{"used_percent":50,"window_minutes":300}}}}"#;
        assert_eq!(parse_record(reserve, 0), None);
    }
    #[test]
    fn silent_completion() {
        let line = br#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"t","last_agent_message":"  \n"}}"#;
        assert!(matches!(parse_record(line, 5), Some(Record::Completed { silent: true, .. })));
    }
    #[test]
    fn session_id() {
        let p = Path::new(r"C:\x\rollout-2026-10-24T18-57-13-01a16d8e-bbb1-7ee3-853c-ff54367b2cb6.jsonl");
        assert_eq!(session_id_from_path(p), "01a16d8e-bbb1-7ee3-853c-ff54367b2cb6");
    }
}
