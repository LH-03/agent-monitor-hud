//! Codex Persistent mode sleeps are interruptible tool calls. The call's
//! "completed" flag only refers to argument generation, not the timer.
use super::jsonl::{self, contains};
use crate::util::time;
use serde::Deserialize;
use std::path::Path;

pub(super) const MAX_MS: i64 = 12 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sleep {
    pub id: String,
    pub started: i64,
    pub until: i64,
}

#[derive(Debug)]
enum Signal {
    Start(Sleep),
    End(String, i64),
    Interrupt(i64),
    Boundary,
}

// Only deserialize the routing and timing fields. In particular, ignore
// encrypted content, tool output, message text and unrelated tool arguments.
#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    timestamp: &'a str,
    #[serde(borrow)]
    payload: Payload<'a>,
}

#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    namespace: Option<&'a str>,
    name: Option<&'a str>,
    call_id: Option<&'a str>,
    #[serde(borrow)]
    arguments: Option<std::borrow::Cow<'a, str>>,
    item: Option<Item<'a>>,
}

#[derive(Deserialize)]
struct Item<'a> {
    kind: Option<&'a str>,
    id: Option<&'a str>,
    #[serde(rename = "durationMs")]
    duration: Option<i64>,
}

#[derive(Deserialize)]
struct Arguments {
    duration_ms: i64,
}

fn start(id: &str, at: i64, ms: i64) -> Option<Signal> {
    if !(1..=MAX_MS).contains(&ms) || id.is_empty() || id.len() > 256 {
        return None;
    }
    Some(Signal::Start(Sleep { id: id.into(), started: at, until: at.checked_add(ms)? }))
}

fn signal(line: &[u8], pending: bool) -> Option<Signal> {
    let head = &line[..line.len().min(1024)];
    let call = contains(head, b"\"function_call\"");
    let item = contains(head, b"\"clock.sleep\"");
    if !(item
        || (call && (contains(line, b"\"sleep\"") || contains(line, b"\"clock.sleep\"")))
        || (pending
            && (contains(head, b"\"function_call_output\"")
                || contains(head, b"\"user_message\"")
                || contains(head, b"\"task_started\"")
                || contains(head, b"\"task_complete\"")
                || contains(head, b"\"turn_aborted\""))))
    {
        return None;
    }
    let e: Envelope = serde_json::from_slice(line).ok()?;
    let p = e.payload;
    let at = time::parse_iso(e.timestamp)?;
    match (e.kind, p.kind) {
        ("response_item", "function_call")
            if matches!((p.namespace, p.name), (Some("clock"), Some("sleep")) | (None, Some("clock.sleep"))) =>
        {
            let args: Arguments = serde_json::from_str(p.arguments.as_deref()?).ok()?;
            start(p.call_id?, at, args.duration_ms)
        }
        ("response_item", "function_call_output") => Some(Signal::End(p.call_id?.into(), at)),
        ("event_msg", "item_started" | "item_completed") => {
            let item = p.item?;
            if item.kind != Some("clock.sleep") {
                return None;
            }
            if p.kind == "item_started" {
                start(item.id?, at, item.duration?)
            } else {
                Some(Signal::End(item.id?.into(), at))
            }
        }
        ("event_msg", "user_message") => Some(Signal::Interrupt(at)),
        ("event_msg", "task_started" | "task_complete" | "turn_aborted") => Some(Signal::Boundary),
        _ => None,
    }
}

/// Some writers flush the extension item before the paired tool output.
/// The throughput tracker needs that same boundary, even on tail replay.
pub(super) fn extension_timing(line: &[u8]) -> Option<(String, bool, i64)> {
    let head = &line[..line.len().min(1024)];
    if !contains(head, b"\"clock.sleep\"") || !contains(head, b"\"event_msg\"") {
        return None;
    }
    match signal(line, true)? {
        Signal::Start(s) => Some((s.id, true, s.started)),
        Signal::End(id, at) => Some((id, false, at)),
        _ => None,
    }
}

impl Sleep {
    pub fn active(&self, now: i64) -> bool {
        self.started <= now.saturating_add(5000) && now < self.until
    }
}

// Returns the timestamp of a real transition, never the planned wake time.
pub(super) fn observe(current: &mut Option<Sleep>, line: &[u8], now: i64) -> Option<i64> {
    match signal(line, current.is_some())? {
        Signal::Start(s) if s.active(now) => {
            if current.as_ref().is_some_and(|old| old.id == s.id) {
                return None;
            }
            let started = s.started;
            *current = Some(s);
            Some(started)
        }
        Signal::End(id, at) if current.as_ref().is_some_and(|s| s.id == id) => {
            *current = None;
            Some(at)
        }
        Signal::Interrupt(at) => current.take().map(|_| at),
        _ => None, // The main lifecycle parser handles accepted turn boundaries.
    }
}

/// Reverse traversal only needs the latest sleep and completions after it.
/// Stop at a turn boundary. Unrelated parallel calls cannot end this timer.
#[derive(Default)]
pub(super) struct Tail {
    pub sleep: Option<Sleep>,
    pub woke_at: Option<i64>,
    ended: Vec<(String, i64)>,
    done: bool,
}

impl Tail {
    pub fn visit(&mut self, line: &[u8], now: i64) -> bool {
        if self.done {
            return false;
        }
        match signal(line, true) {
            Some(Signal::Start(s)) => {
                if let Some((_, at)) = self.ended.iter().find(|(id, _)| *id == s.id) {
                    self.woke_at = Some(*at);
                } else if s.active(now) {
                    self.sleep = Some(s);
                }
                self.done = true;
            }
            Some(Signal::End(id, at)) => self.ended.push((id, at)),
            Some(Signal::Boundary | Signal::Interrupt(_)) => self.done = true,
            None => {}
        }
        !self.done
    }
}

/// On attach, probe a small tail before admitting an older rollout. Never
/// extend ordinary task retention or hydrate twelve hours of old sessions.
pub(super) fn pending(path: &Path, now: i64) -> bool {
    let mut tail = Tail::default();
    jsonl::read_tail_reverse(path, 64 * 1024, 64, |line| tail.visit(line, now)).is_ok() && tail.sleep.is_some()
}
