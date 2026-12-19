//! Temporary presentation for multiple scheduled sleeps. Never write this
//! state to the user's list override, display mode, or detached-window map.
use crate::engine::View;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SleepGroup {
    #[default]
    Normal,
    Folded,
    Inspecting,
    Manual,
}

pub(super) fn eligible(view: &View, now: i64) -> bool {
    !view.paused
        && !matches!(view.overall_status, "waiting" | "error" | "aborted")
        && view.tasks.len() > 1
        && view.tasks.iter().all(|t| {
            t.status == "sleeping"
                && t.sleep_until.is_some_and(|until| until > now)
                && t.notice.is_none()
                && t.attention_until <= now
                && t.context_alert_until <= now
        })
}

impl SleepGroup {
    pub fn update(&mut self, view: &View, now: i64, interacting: bool) -> bool {
        let previous = *self;
        if !eligible(view, now) {
            *self = Self::Normal;
        } else if *self == Self::Normal && !interacting {
            *self = Self::Folded;
        }
        previous != *self
    }

    pub fn grouped(self) -> bool {
        matches!(self, Self::Folded | Self::Inspecting)
    }

    pub fn list_visible(self, usual: bool) -> bool {
        match self {
            Self::Folded => false,
            Self::Inspecting => true,
            _ => usual,
        }
    }

    pub fn toggle(&mut self) -> bool {
        *self = match *self {
            Self::Folded => Self::Inspecting,
            Self::Inspecting => Self::Folded,
            _ => return false,
        };
        true
    }

    /// An explicit choice of layout wins for the rest of this sleep cycle.
    pub fn use_manual_layout(&mut self) {
        if self.grouped() {
            *self = Self::Manual;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::preview::synthetic;

    fn sleepers() -> View {
        let tasks = (1..=6)
            .map(|n| {
                let mut t = synthetic(n, 1_000);
                t.status = "sleeping";
                t.sleep_until = Some(30_000 + i64::from(n) * 1000);
                t
            })
            .collect();
        View { tasks, ..View::default() }
    }

    #[test]
    fn inspection_is_temporary_and_restore_respects_the_original_layout() {
        for expanded in [false, true] {
            let mut view = sleepers();
            let mut group = SleepGroup::default();
            assert!(!group.update(&view, 1_000, true));
            assert!(group.update(&view, 2_000, false));
            assert!(!group.list_visible(expanded));
            assert!(group.toggle());
            assert!(group.list_visible(expanded));
            assert!(!group.update(&view, 3_000, false));
            assert!(group.grouped());
            view.tasks[3].status = "active";
            assert!(group.update(&view, 4_000, false));
            assert!(!group.grouped());
            assert_eq!(group.list_visible(expanded), expanded);
            view.tasks[3].status = "sleeping";
            assert!(group.update(&view, 5_000, false));
            group.use_manual_layout();
            assert!(!group.update(&view, 6_000, false));
            assert!(!group.grouped());
            assert!(!group.toggle());
        }
    }

    #[test]
    fn one_timer_or_any_live_work_or_alert_prevents_auto_fold() {
        let mut view = sleepers();
        for status in ["active", "waiting", "aborted", "error", "idle", "completed"] {
            view.tasks[2].status = status;
            assert!(!eligible(&view, 1000));
        }
        view.tasks[2].status = "sleeping";
        view.tasks[2].attention_until = 8000;
        assert!(!eligible(&view, 7000));
        assert!(eligible(&view, 8000));
        assert!(!eligible(&view, 31000));
        view.tasks[0].notice = Some(crate::engine::Notice {
            text: "test".into(),
            until: 12000,
            recipe: None,
            agent: crate::engine::Source::Codex,
            revision: 1,
        });
        assert!(!eligible(&view, 9000));
        view.tasks[0].notice = None;
        view.tasks.truncate(1);
        assert!(!eligible(&view, 9000));
    }
}
