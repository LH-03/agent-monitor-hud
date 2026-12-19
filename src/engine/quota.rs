//! Shared Codex quota protocol. Both app-server and rollout logs report
//! actual windows. Their order and the plan name do not determine duration.

use crate::model::Snapshot;
use serde_json::Value;

pub const FIVE_HOURS: u32 = 300;
pub const WEEK: u32 = 10_080;
pub const MAX_AGE_MS: i64 = 5 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub minutes: Option<u32>,
    pub remaining: f64,
    pub reset_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Credits {
    Unlimited,
    Available,
    Amount(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spending {
    Unlimited,
    Capped {
        remaining: f64,
        reset_at: Option<i64>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Allowance {
    pub at: i64,
    pub windows: [Option<Window>; 2],
    pub credits: Option<Credits>,
    pub individual: Option<Spending>,
    pub reset_credits: Option<u32>,
    pub spending_blocked: bool,
}

fn field<'a>(o: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
    o.get(camel).or_else(|| o.get(snake))
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}

fn reset_time(obj: &Value) -> Option<i64> {
    let v = field(obj, "resetsAt", "resets_at")?;
    let seconds = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
    (seconds > 0).then(|| seconds.checked_mul(1000)).flatten()
}

fn window(v: &Value) -> Option<Window> {
    let used = number(field(v, "usedPercent", "used_percent")?)?;
    if used < 0.0 {
        return None;
    }
    let minutes = field(v, "windowDurationMins", "window_minutes")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0);
    Some(Window {
        minutes,
        remaining: (100.0 - used).max(0.0),
        reset_at: reset_time(v),
    })
}

fn credits(c: &Value) -> Option<Credits> {
    if c.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return Some(Credits::Unlimited);
    }
    if let Some(n) = c.get("balance").and_then(number) {
        return Some(Credits::Amount(n));
    }
    (field(c, "hasCredits", "has_credits").and_then(Value::as_bool) == Some(true))
        .then_some(Credits::Available)
}

fn spending(s: &Value) -> Option<Spending> {
    if s.get("limit")
        .and_then(Value::as_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("unlimited"))
    {
        return Some(Spending::Unlimited);
    }
    number(s.get("limit")?)?;
    let remaining = number(field(s, "remainingPercent", "remaining_percent")?)?;
    Some(Spending::Capped {
        remaining: remaining.clamp(0.0, 100.0),
        reset_at: reset_time(s),
    })
}

impl Allowance {
    pub fn parse(limits: &Value, at: i64) -> Option<Self> {
        if field(limits, "limitId", "limit_id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.trim().is_empty() && !id.trim().eq_ignore_ascii_case("codex"))
        {
            return None;
        }
        let mut windows = [
            limits.get("primary").and_then(window),
            limits.get("secondary").and_then(window),
        ];
        windows.sort_by_key(|w| w.and_then(|w| w.minutes).unwrap_or(u32::MAX));
        let credits = limits.get("credits").and_then(credits);
        let individual = field(limits, "individualLimit", "individual_limit").and_then(spending);
        let spending_blocked = field(limits, "spendControlReached", "spend_control_reached")
            .and_then(Value::as_bool)
            == Some(true);
        // Explicitly empty windows retire the previous subscription. Missing
        // or malformed telemetry is not evidence of a plan change.
        let empty = ["primary", "secondary"]
            .iter()
            .all(|k| limits.get(k).is_some_and(Value::is_null));
        if !empty
            && windows.iter().all(Option::is_none)
            && credits.is_none()
            && individual.is_none()
            && !spending_blocked
        {
            return None;
        }
        Some(Self {
            at,
            windows,
            credits,
            individual,
            spending_blocked,
            reset_credits: None,
        })
    }

    pub fn available(&self) -> bool {
        self.at > 0
    }

    pub fn live(mut self, now: i64) -> Option<Self> {
        if !self.available() || !(-5_000..MAX_AGE_MS).contains(&now.saturating_sub(self.at)) {
            return None;
        }
        // At reset, wait for a fresh value. Never invent a 100% reading.
        for w in &mut self.windows {
            if w.is_some_and(|w| w.reset_at.is_some_and(|at| at <= now)) {
                *w = None;
            }
        }
        if matches!(self.individual,Some(Spending::Capped { reset_at:Some(at), .. }) if at <= now) {
            self.individual = None;
        }
        Some(self)
    }

    pub fn remaining(&self, minutes: u32) -> Option<f64> {
        self.windows
            .iter()
            .flatten()
            .find(|w| w.minutes == Some(minutes))
            .map(|w| w.remaining)
    }

    pub fn weekly(&self) -> Option<f64> {
        self.remaining(WEEK)
    }
    pub fn five_hour(&self) -> Option<f64> {
        self.remaining(FIVE_HOURS)
    }

    pub fn apply(&self, snapshot: &mut Snapshot) {
        snapshot.weekly_remaining = self.weekly();
        snapshot.five_hour_remaining = self.five_hour();
        snapshot.allowance_at = self.available().then_some(self.at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn periods_come_from_durations_not_plan_or_slot() {
        for (mins, five, week) in [
            (15, None, None),
            (240, None, None),
            (300, Some(0.0), None),
            (360, None, None),
            (1440, None, None),
            (10080, None, Some(0.0)),
            (43200, None, None),
        ] {
            for slot in ["primary", "secondary"] {
                let doc =
                    json!({"planType":"pro", (slot):{"windowDurationMins":mins,"usedPercent":100}});
                let q = Allowance::parse(&doc, 1).unwrap();
                assert_eq!((q.five_hour(), q.weekly()), (five, week));
                assert_eq!(q.remaining(mins), Some(0.0));
            }
        }
        let unknown = json!({"primary":{"usedPercent":0,"windowDurationMins":null}});
        let q = Allowance::parse(&unknown, 1).unwrap();
        assert_eq!((q.weekly(), q.five_hour()), (None, None));
        assert!(
            q.windows
                .iter()
                .flatten()
                .any(|w| w.remaining == 100.0 && w.minutes.is_none())
        );
        assert!(Allowance::parse(&json!({"primary":{"used_percent":"NaN"}}), 1).is_none());
    }

    #[test]
    fn resets_remove_only_the_expired_window_and_never_guess_recovery() {
        let limits = json!({"primary":{"used_percent":5,"window_minutes":10080,"resets_at":900},
            "secondary":{"used_percent":98,"window_minutes":300,"resets_at":100}});
        let q = Allowance::parse(&limits, 50_000).unwrap();
        assert_eq!(q.live(99_999).unwrap().five_hour(), Some(2.0));
        let after = q.live(100_000).unwrap();
        assert_eq!((after.five_hour(), after.weekly()), (None, Some(95.0)));
        assert!(q.live(350_000).is_none());
    }

    #[test]
    fn credits_caps_and_complete_empty_reads_are_not_timed_limits() {
        let limits = json!({"primary":null,"secondary":null,
            "credits":{"balance":"35.25","hasCredits":true,"unlimited":false},
            "individualLimit":{"limit":"unlimited","remainingPercent":100}});
        let q = Allowance::parse(&limits, 100).unwrap();
        assert_eq!(q.individual, Some(Spending::Unlimited));
        assert_eq!(q.credits, Some(Credits::Amount(35.25)));
        assert_eq!((q.five_hour(), q.weekly()), (None, None));
        let capped = Allowance::parse(
            &json!({"individual_limit":{"limit":"100","remaining_percent":13}}),
            1,
        )
        .unwrap();
        assert!(matches!(
            capped.individual,
            Some(Spending::Capped {
                remaining: 13.0,
                ..
            })
        ));
        assert!(
            Allowance::parse(&json!({"primary":null,"secondary":null}), 1)
                .unwrap()
                .available()
        );
        assert!(Allowance::parse(&json!({}), 1).is_none());
    }
}
