//! Today's token/cost ledger and the per-minute activity rhythm shown in the
//! main bubble. Built from task-total increments observed across all sources;
//! persisted per local day so a restart neither loses nor double-counts work.

use crate::util::{fsx, json, time};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// Minutes of history kept for the rhythm sparkline.
pub const MINUTES: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LedgerView {
    pub today_tokens: i64,
    pub today_cost: Option<f64>,
    /// Tokens per minute, oldest first, ending with the current minute.
    pub minutes: Vec<i64>,
}

pub struct Ledger {
    path: PathBuf,
    day: i32,
    today_tokens: i64,
    today_cost: f64,
    cost_known: bool,
    /// (minute index since epoch, tokens)
    minutes: VecDeque<(i64, i64)>,
    /// Keep one previous day's watermarks across midnight and restarts.
    seen: HashMap<String, Baseline>,
    midnight: i64,
    dirty: bool,
    last_save: i64,
}

#[derive(Clone, Copy, PartialEq)]
struct Baseline {
    total: i64,
    cost: Option<f64>,
    day: i32,
    missing_price: bool,
}

fn local_day(ms: i64) -> i32 {
    let date = time::local_parts(ms);
    i32::from(date.wYear) * 10000 + i32::from(date.wMonth) * 100 + i32::from(date.wDay)
}

/// Local midnight of the day containing `ms`.
pub fn day_start(ms: i64) -> i64 {
    let day = local_day(ms);
    let mut lo = ms - 26 * 3_600_000;
    let mut hi = ms;
    // Binary search for the first millisecond of `day` (DST-safe).
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if local_day(mid) < day { lo = mid } else { hi = mid }
    }
    hi
}

impl Ledger {
    pub fn load(state_root: &Path, now: i64) -> Ledger {
        let path = state_root.join("ledger.json");
        let mut ledger = Ledger {
            path: path.clone(),
            day: local_day(now),
            today_tokens: 0,
            today_cost: 0.0,
            cost_known: true,
            minutes: VecDeque::new(),
            seen: HashMap::new(),
            midnight: day_start(now),
            dirty: false,
            last_save: now,
        };
        let Ok(text) = fsx::read_text(&path) else { return ledger };
        let Ok(doc) = json::parse_lenient(&text) else { return ledger };
        let Some(saved_day) = doc.get("day").and_then(Value::as_i64).map(|d| d as i32) else { return ledger };
        let yesterday = local_day(ledger.midnight - 1);
        if saved_day != ledger.day && saved_day != yesterday { return ledger; }
        if saved_day == ledger.day {
            ledger.today_tokens = doc.get("tokens").and_then(Value::as_i64).unwrap_or(0).max(0);
            ledger.today_cost = doc.get("cost").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
            ledger.cost_known = doc.get("incompleteHistory").and_then(Value::as_bool).map(|v| !v)
                .unwrap_or_else(|| doc.get("costKnown").and_then(Value::as_bool).unwrap_or(true));
        }
        if let Some(minutes) = doc.get("minutes").and_then(Value::as_array) {
            for m in minutes {
                if let (Some(i), Some(t)) = (m.get(0).and_then(Value::as_i64), m.get(1).and_then(Value::as_i64)) {
                    ledger.minutes.push_back((i, t));
                }
            }
        }
        if let Some(seen) = doc.get("seen").and_then(Value::as_object) {
            for (k, v) in seen {
                let Some(total) = v.get(0).and_then(Value::as_i64).filter(|t| *t >= 0) else { continue };
                let day = v.get(2).and_then(Value::as_i64).map_or(saved_day, |v| v as i32);
                if day != ledger.day && day != yesterday { continue; }
                let missing = v.get(3).and_then(Value::as_bool).unwrap_or(false);
                let cost = v.get(1).and_then(Value::as_f64).filter(|_| !missing || day == ledger.day);
                ledger.seen.insert(k.clone(), Baseline { total, cost, day, missing_price: missing && day == ledger.day });
            }
        }
        ledger
    }

    pub fn roll_day(&mut self, now: i64) {
        let day = local_day(now);
        if day != self.day {
            self.day = day;
            self.today_tokens = 0;
            self.today_cost = 0.0;
            self.cost_known = true;
            self.midnight = day_start(now);
            let yesterday = local_day(self.midnight - 1);
            self.seen.retain(|_, b| {
                if b.missing_price { b.cost = None; b.missing_price = false; }
                b.day == yesterday
            });
            self.dirty = true;
        }
    }

    /// A client re-enabled by the user starts at its current counters.
    pub fn resume(&mut self, key: String, total: i64, cost: Option<f64>) {
        let next = Baseline { total, cost, day: self.day, missing_price: false };
        if self.seen.insert(key, next).is_some_and(|b| b.missing_price) {
            self.cost_known = false;
        }
        self.dirty = true;
    }

    /// Delayed pre-midnight records only advance the watermark.
    pub fn observe(&mut self, key: &str, total: i64, cost: Option<f64>, started_at: i64, at: i64, now: i64) {
        let previous = self.seen.get(key).copied();
        if previous.is_some_and(|old| total < old.total) { return; }
        let old = previous.unwrap_or(Baseline {
            total: 0, cost: Some(0.0), day: self.day, missing_price: false,
        });
        let baseline_only = at < self.midnight || (previous.is_none() && started_at < self.midnight);
        let delta = if baseline_only { 0 } else { total - old.total };
        let mut next = Baseline { total, cost, day: self.day, missing_price: false };
        if !baseline_only {
            match (cost, old.cost) {
                (Some(value), Some(before)) => {
                    self.today_cost = (self.today_cost + (value - before)).max(0.0);
                }
                (None, _) => {
                    next.cost = old.cost;
                    next.missing_price = delta > 0 || old.missing_price;
                }
                (Some(_), None) if delta > 0 || old.missing_price => self.cost_known = false,
                _ => {}
            }
        } else if old.missing_price {
            // We cannot resolve an earlier unpriced interval across a gap.
            self.cost_known = false;
        }
        if previous != Some(next) {
            self.seen.insert(key.to_string(), next);
            self.dirty = true;
        }
        if delta <= 0 { return; }
        self.today_tokens += delta;
        let minute = now / 60_000;
        match self.minutes.back_mut() {
            Some((m, t)) if *m == minute => *t += delta,
            _ => self.minutes.push_back((minute, delta)),
        }
        while self.minutes.front().is_some_and(|(m, _)| minute - m >= MINUTES as i64) {
            self.minutes.pop_front();
        }
        self.dirty = true;
    }

    pub fn view(&self, now: i64) -> LedgerView {
        let minute = now / 60_000;
        let mut minutes = vec![0i64; MINUTES];
        for (m, t) in &self.minutes {
            let age = minute - m;
            if (0..MINUTES as i64).contains(&age) {
                minutes[MINUTES - 1 - age as usize] += t;
            }
        }
        let today = local_day(now) == self.day;
        LedgerView {
            today_tokens: if today { self.today_tokens } else { 0 },
            today_cost: (today && self.cost_known && !self.seen.values().any(|b| b.missing_price)).then_some(self.today_cost),
            minutes,
        }
    }

    /// Writes at most once a minute while something changed.
    pub fn maybe_save(&mut self, now: i64) {
        if !self.dirty || now - self.last_save < 60_000 {
            return;
        }
        self.save(now);
    }

    pub fn save(&mut self, now: i64) {
        self.last_save = now;
        let seen: serde_json::Map<String, Value> = self.seen.iter()
            .map(|(k, b)| (k.clone(), json!([b.total, b.cost, b.day, b.missing_price]))).collect();
        let doc = json!({
            "version": 2,
            "day": self.day,
            "tokens": self.today_tokens,
            "cost": self.today_cost,
            "costKnown": self.cost_known && !self.seen.values().any(|b| b.missing_price),
            "incompleteHistory": !self.cost_known,
            "minutes": self.minutes.iter().map(|(m, t)| json!([m, t])).collect::<Vec<_>>(),
            "seen": seen,
        });
        self.dirty = fsx::write_atomic(&self.path, doc.to_string().as_bytes()).is_err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_carries_only_the_baseline_even_after_restart() {
        let dir = std::env::temp_dir().join(format!("hud-midnight-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let midnight = day_start(time::now_ms());
        let start = midnight - 120_000;
        let mut ledger = Ledger::load(&dir, start);
        ledger.observe("a", 1000, Some(1.0), start, start, start);
        ledger.save(midnight - 1);
        for mut l in [ledger, Ledger::load(&dir, midnight)] {
            l.roll_day(midnight);
            l.observe("a", 1300, Some(1.3), start, midnight, midnight);
            l.observe("a", 1350, Some(1.35), start, midnight+1, midnight+1);
            l.observe("a", 900, Some(0.9), start, start, midnight+2);
            let v = l.view(midnight+2);
            assert_eq!(v.today_tokens, 350);
            assert!((v.today_cost.unwrap() - 0.35).abs() < 1e-9);
            l.observe("b", 300, None, midnight, midnight, midnight+3);
            assert_eq!(l.view(midnight+3).today_cost, None);
            l.observe("b", 300, Some(0.1), midnight, midnight, midnight+4);
            assert!((l.view(midnight+4).today_cost.unwrap() - 0.45).abs() < 1e-9);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn counts_today_once_and_baselines_older_tasks() {
        let dir = std::env::temp_dir().join(format!("hud-ledger-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let now = time::now_ms();
        let mut l = Ledger::load(&dir, now);
        l.observe("old", 5_000, Some(1.0), day_start(now) - 10_000, now, now);
        l.observe("new", 300, Some(0.1), now - 1000, now, now);
        assert_eq!(l.view(now).today_tokens, 300);
        l.observe("old", 5_200, Some(1.5), day_start(now) - 10_000, now, now);
        l.observe("new", 300, Some(0.2), now - 1000, now, now);
        l.observe("new", 300, Some(0.15), now - 1000, now, now);
        let v = l.view(now);
        assert_eq!(v.today_tokens, 500);
        assert!((v.today_cost.unwrap() - 0.65).abs() < 1e-9);
        assert_eq!(*v.minutes.last().unwrap(), 500);
        l.save(now);
        let mut again = Ledger::load(&dir, now);
        again.observe("new", 300, Some(0.15), now - 1000, now, now);
        assert_eq!(again.view(now).today_tokens, 500);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
