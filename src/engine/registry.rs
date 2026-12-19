//! `task-registry.json`: the small, privacy-safe routing table read by the
//! MCP mode (task numbers, workspace leaf, coarse status, client labels) plus
//! the allowance handoff advisory. No titles or conversation content.

use crate::config::Settings;
use crate::locale::Locale;
use super::AccountView;
use crate::util::{fsx, time};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RegistryTask {
    pub task_number: u32,
    pub workspace: String,
    pub status: String,
    pub client: String,
    pub provider: String,
    pub profile: String,
    pub agent: String,
    pub updated_at: String,
}

#[derive(Default)]
pub struct QuotaGuard {
    previous: String,
}

impl QuotaGuard {
    /// A publisher tick and a client's checkpoint are independent observers.
    /// In particular, background polling cannot consume another client's alert.
    pub fn observe(&mut self, state: &str) -> (&'static str, bool) {
        let old = self.previous.as_str();
        let result = match (old, state) {
            (_, "disabled") => ("disabled", false),
            (_, "unavailable") => ("unavailable", false),
            (a, b) if a == b => ("steady", false),
            ("prepare_handoff", "handoff_now") => ("escalated_handoff", true),
            ("handoff_now", "prepare_handoff") => ("deescalated", false),
            (_, "prepare_handoff") => ("entered_prepare", true),
            (_, "handoff_now") => ("entered_handoff", true),
            ("prepare_handoff" | "handoff_now", "clear") => ("recovered", false),
            _ => ("clear", false),
        };
        if old != state { state.clone_into(&mut self.previous); }
        result
    }

    pub fn build(&mut self, settings: &Settings, locale: &Locale, account: &AccountView) -> Value {
        let five = account.codex.and_then(|q| q.five_hour());
        let weekly = account.codex.and_then(|q| q.weekly());
        let observed_at = account.codex.map(|q| time::local_iso(q.at)).unwrap_or_default();
        if !settings.quota.enabled {
            self.observe("disabled");
            return json!({
                "state": "disabled", "event": "disabled", "should_alert": false,
                "five_hour_remaining_percent": five, "weekly_remaining_percent": weekly,
                "observed_at": observed_at,
                "instruction": "HUD allowance handoff protection is off in Settings. Do not activate a quota-based handoff."
            });
        }
        if five.is_none() && weekly.is_none() {
            self.observe("unavailable");
            return json!({
                "state": "unavailable", "event": "unavailable", "should_alert": false,
                "five_hour_remaining_percent": null, "weekly_remaining_percent": null, "observed_at": "",
                "instruction": "No locally observed Codex allowance is available. Do not guess a limit or interrupt work."
            });
        }
        let q = &settings.quota;
        let below = |value: Option<f64>, limit: i64| value.is_some_and(|v| v <= limit as f64);
        let state = if below(five, q.handoff_five_hour) || below(weekly, q.handoff_weekly) {
            "handoff_now"
        } else if below(five, q.prepare_five_hour) || below(weekly, q.prepare_weekly) {
            "prepare_handoff"
        } else {
            "clear"
        };
        let (event, alert) = self.observe(state);
        let instruction = match state {
            "handoff_now" if !q.handoff_instruction.trim().is_empty() => q.handoff_instruction.clone(),
            "handoff_now" => locale.get("quotaGuardHandoffDefault").to_string(),
            "prepare_handoff" if !q.prepare_instruction.trim().is_empty() => q.prepare_instruction.clone(),
            "prepare_handoff" => locale.get("quotaGuardPrepareDefault").to_string(),
            _ => "Observed allowance is above the conservative handoff threshold. Continue normally, but check again before an expensive or broad step.".into(),
        };
        json!({
            "state": state, "event": event, "should_alert": alert,
            "five_hour_remaining_percent": five, "weekly_remaining_percent": weekly,
            "observed_at": observed_at, "instruction": instruction
        })
    }
}

/// A heartbeat every 30 seconds tolerates two missed publications.
pub const MAX_AGE_MS: i64 = 90_000;

#[derive(Default)]
pub struct Publisher {
    last: Option<(Vec<RegistryTask>, Value)>,
    saved_at: i64,
    retry_at: i64,
    owner: Option<String>,
}

impl Publisher {
    pub fn publish(&mut self, path: &Path, tasks: Vec<RegistryTask>, quota: Value, now: i64) {
        if (1..=2_000).contains(&(self.retry_at - now)) { return; }
        if (0..30_000).contains(&(now - self.saved_at))
            && self.last.as_ref().is_some_and(|(t, q)| *t == tasks && *q == quota) {
            return;
        }
        if self.owner.is_none() {
            self.owner = crate::control::process_identity(std::process::id());
        }
        let doc = json!({
            "version": 3,
            "owner": self.owner,
            "heartbeat_ms": now,
            "generated_at": time::local_iso(now),
            "quota_guard": quota,
            "tasks": tasks,
        });
        match fsx::write_atomic(path, doc.to_string().as_bytes()) {
            Ok(()) => {
                self.saved_at = now;
                self.last = Some((tasks, quota));
                self.retry_at = 0;
            }
            Err(_) => self.retry_at = now + 2_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_is_reported_once_per_consumer_at_their_next_checkpoint() {
        let mut publisher = QuotaGuard::default();
        let mut client = QuotaGuard::default();
        assert_eq!(publisher.observe("prepare_handoff"), ("entered_prepare", true));
        assert_eq!(publisher.observe("prepare_handoff"), ("steady", false));
        assert_eq!(client.observe("prepare_handoff"), ("entered_prepare", true));
        assert_eq!(client.observe("prepare_handoff"), ("steady", false));
        assert_eq!(client.observe("handoff_now"), ("escalated_handoff", true));
        assert_eq!(client.observe("prepare_handoff"), ("deescalated", false));
        assert_eq!(client.observe("clear"), ("recovered", false));
        assert_eq!(client.observe("disabled"), ("disabled", false));
        assert_eq!(client.observe("unavailable"), ("unavailable", false));
    }

    #[test]
    fn registry_retries_unchanged_content_after_a_write_failure() {
        let dir = std::env::temp_dir().join(format!("hud-publish-{}",std::process::id()));
        std::fs::write(&dir, "blocked").unwrap();
        let path = dir.join("task-registry.json");
        let mut writer = Publisher::default();
        let now = time::now_ms();
        writer.publish(&path, vec![], Value::Null, now);
        assert!(writer.last.is_none());
        std::fs::remove_file(&dir).unwrap();
        writer.publish(&path, vec![], Value::Null, now + 2500);
        assert!(path.exists());
        writer.publish(&path, vec![], Value::Null, now + 35_000);
        assert_eq!(writer.saved_at, now + 35_000);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
