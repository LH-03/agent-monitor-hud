//! The engine thread: owns the task table, reacts to watcher wakes and UI
//! commands, adapts its cadence, writes the registry and publishes views.

use crate::config::Settings;
use crate::engine::{self, Engine, View, allowance, notices, registry};
use crate::locale::Catalog;
use crate::paths::HudPaths;
use crate::util::time;
use crate::watch;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub enum Command {
    Paths(Vec<PathBuf>),
    Rescan,
    Settings(Box<Settings>),
    Dismiss(String),
    DismissNotice(String),
    Pause(bool),
    Official(u64, Option<allowance::Official>),
    AntigravityQuota(u64, Option<engine::antigravity_quota::Reading>),
    /// Opening settings requests fresh account readings, with a short throttle.
    RefreshAccounts,
    /// The stored DeepSeek key changed: re-read the balance now.
    DshKeyChanged,
    DshBalance(u64, Result<engine::dsh_balance::Balance, engine::dsh_balance::Failure>),
    Quit,
}

pub struct Shared {
    view: Mutex<Arc<View>>,
}

impl Shared {
    pub fn view(&self) -> Arc<View> {
        self.view.lock().unwrap().clone()
    }
}

pub struct Handle {
    pub tx: Sender<Command>,
    pub shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Command::Quit);
        // Only the engine owns the ledger and cost checkpoints. Finish its
        // final flush before main exits. Network helpers are never joined.
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

pub fn spawn(paths: HudPaths, settings: Settings, catalog: Catalog, notify: impl Fn() + Send + 'static) -> Handle {
    let (tx, rx) = channel::<Command>();
    let shared = Arc::new(Shared { view: Mutex::new(Arc::new(View::default())) });
    let stop = Arc::new(AtomicBool::new(false));
    let engine = Engine::new(paths.clone(), settings);
    let mut roots = engine.watch_roots();
    roots.push((paths.state_root.clone(), true));
    let watch_tx = tx.clone();
    watch::spawn(roots, stop.clone(), move |event| {
        let command = match event {
            watch::WatchEvent::Paths(paths) => {
                // Session logs, title indexes, DSH checkpoints and
                // notices are all JSON/JSONL; other churn (SQLite WAL, temp
                // files) must not wake the engine.
                let paths: Vec<PathBuf> = paths
                    .into_iter()
                    .filter(|p| p.is_dir() || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("json")))
                    .collect();
                if paths.is_empty() {
                    return;
                }
                Command::Paths(paths)
            }
            watch::WatchEvent::Overflow => Command::Rescan,
        };
        let _ = watch_tx.send(command);
    });
    let thread_shared = shared.clone();
    let self_tx = tx.clone();
    let worker = std::thread::Builder::new()
        .name("hud-engine".into())
        .stack_size(1024 * 1024)
        .spawn(move || run(engine, catalog, rx, self_tx, thread_shared, notify))
        .expect("engine thread");
    Handle { tx, shared, stop, worker: Some(worker) }
}

/// A slow reply from a previous key, disabled source or paused session must
/// neither overwrite fresh data nor mark a newer request as finished.
#[derive(Default)]
struct Request {
    serial: u64,
    running: bool,
}

impl Request {
    fn start(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.running = true;
        self.serial
    }
    fn invalidate(&mut self) {
        self.running = false;
    }
    fn finish(&mut self, ticket: u64) -> bool {
        if !self.running || self.serial != ticket { return false; }
        self.running = false;
        true
    }
}

fn run(mut engine: Engine, catalog: Catalog, rx: Receiver<Command>, self_tx: Sender<Command>, shared: Arc<Shared>, notify: impl Fn()) {
    let paths = engine.paths.clone();
    let notifications_dir = paths.notifications_dir();
    let _ = std::fs::create_dir_all(&notifications_dir);
    let registry_path = paths.registry_path();
    let mut publisher = registry::Publisher::default();
    let mut quota = registry::QuotaGuard::default();
    let mut last_view: Option<View> = None;
    let mut last_notice_scan = time::MIN;
    let mut responsive_until = 0i64;
    let mut official_request = Request::default();
    let mut official_next = time::now_ms() + 1_000;
    let mut official_last = time::MIN;
    let mut balance_request = Request::default();
    let mut balance_next = time::now_ms() + 3_000;
    let mut balance_last = time::MIN;
    let mut balance_retry_after = time::MIN;
    let mut dsh_usage_seen = time::MIN;
    let mut agy_request = Request::default();
    let mut agy_was_active = false;
    let mut agy_next = time::now_ms() + 1_000;
    let mut agy_last = time::MIN;

    let now = time::now_ms();
    engine.full_scan(now);
    engine.poll_backlog(now);

    loop {
        let now = time::now_ms();
        let cadence = if engine.paused {
            1500
        } else if now < responsive_until || engine.has_backlog() {
            drop(crate::util::prof::probe(if engine.has_backlog() { crate::util::prof::FAST_BACKLOG } else { crate::util::prof::FAST_RESPONSIVE }));
            250
        } else if engine.busiest_status(now) != "idle" {
            800
        } else {
            1500
        };
        let mut commands = Vec::new();
        match rx.recv_timeout(Duration::from_millis(cadence)) {
            Ok(cmd) => commands.push(cmd),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                engine.ledger.save(time::now_ms());
                engine.costs.save(time::now_ms(), true);
                return;
            }
        }
        while let Ok(cmd) = rx.try_recv() {
            commands.push(cmd);
        }
        let now = time::now_ms();
        let _loop_probe = crate::util::prof::probe(crate::util::prof::LOOP);
        crate::util::prof::maybe_report(now);
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        let mut rescan = false;
        let mut check_notices = now - last_notice_scan >= 30_000;
        for cmd in commands {
            match cmd {
                Command::Quit => {
                    engine.ledger.save(now);
                    engine.costs.save(now, true);
                    return;
                }
                Command::Paths(paths_changed) => {
                    for path in paths_changed {
                        if path == paths.codex_home.join("auth.json") {
                            // A login change invalidates all previous readings. Only
                            // inspect the file event, never open the credential file.
                            official_request.invalidate();
                            official_next = now.max(official_last + 5_000);
                            engine.official_allowance = Some(allowance::Official { at: now, ..Default::default() });
                        } else if path.starts_with(&notifications_dir) {
                            check_notices = true;
                        } else if !path.starts_with(&paths.state_root)
                            && (path.is_dir() || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("json")))
                        {
                            // Only session logs, title indexes and DSH checkpoints matter;
                            // database/WAL churn must not speed the loop up.
                            changed_paths.push(path);
                        }
                    }
                }
                Command::Rescan => rescan = true,
                Command::Settings(settings) => {
                    let sources = &settings.sources;
                    let previous = &engine.settings.sources;
                    if sources.codex_account() != previous.codex_account() {
                        official_request.invalidate();
                        official_next = now;
                    }
                    if sources.deepseek_account() != previous.deepseek_account() {
                        balance_request.invalidate();
                        balance_next = now;
                    }
                    if sources.antigravity != previous.antigravity {
                        agy_request.invalidate();
                        agy_next = now;
                    }
                    rescan |= sources != previous || settings.active_window_minutes != engine.settings.active_window_minutes;
                    engine.update_settings(*settings);
                }
                Command::Dismiss(key) => engine.dismiss(&key),
                Command::DismissNotice(key) => engine.dismiss_notice(&key),
                Command::Pause(paused) => {
                    if paused {
                        balance_request.invalidate();
                        official_request.invalidate();
                        agy_request.invalidate();
                    } else {
                        // Watcher events are intentionally ignored during pause.
                        rescan = true;
                        balance_next = now;
                        official_next = now;
                        agy_next = now;
                    }
                    engine.set_paused(paused);
                    engine.revision += 1;
                }
                Command::DshKeyChanged => {
                    balance_request.invalidate();
                    balance_next = now;
                    balance_retry_after = time::MIN;
                    engine.dsh_balance = None;
                    engine.dsh_balance_failure = None;
                    engine.revision += 1;
                }
                Command::DshBalance(ticket, result) => {
                    if !balance_request.finish(ticket) { continue; }
                    match result {
                        Ok(balance) => {
                            engine.dsh_balance = Some((balance, now));
                            engine.dsh_balance_failure = None;
                            balance_retry_after = time::MIN;
                        }
                        Err(failure) => {
                            if failure == engine::dsh_balance::Failure::Unauthorized {
                                engine.dsh_balance = None;
                            }
                            balance_retry_after = now + match failure { engine::dsh_balance::Failure::Unauthorized => 300_000, engine::dsh_balance::Failure::Network => 30_000, _ => 60_000 };
                            balance_next = balance_retry_after;
                            engine.dsh_balance_failure = Some(failure);
                        }
                    }
                    engine.revision += 1;
                }
                Command::Official(ticket, result) => {
                    if !official_request.finish(ticket) { continue; }
                    if let Some(reading) = result {
                        if engine.official_allowance.as_ref() != Some(&reading) {
                            engine.official_allowance = Some(reading);
                            engine.revision += 1;
                        }
                    } else {
                        // Retain the last observation during temporary failures.
                        official_next = now + 30_000;
                    }
                }
                Command::AntigravityQuota(ticket, reading) => {
                    if !agy_request.finish(ticket) { continue; }
                    if let Some(reading) = reading {
                        engine.antigravity_quota = Some(reading);
                        engine.revision += 1;
                    } else {
                        agy_next = agy_next.max(now + 30_000);
                    }
                }
                Command::RefreshAccounts => {
                    agy_next = agy_next.min(now.max(agy_last + 5_000));
                    official_next = official_next.min(now.max(official_last + 5_000));
                    balance_next = balance_next.min(now.max(balance_last + 5_000));
                }
            }
        }
        if !engine.paused {
            if rescan || engine.full_scan_due(now) {
                let _p = crate::util::prof::probe(crate::util::prof::FULL_SCAN);
                engine.full_scan(now);
            } else if engine.activity_query_due(now) {
                let _p = crate::util::prof::probe(crate::util::prof::ACTIVITY);
                engine.full_scan_activity(now);
            }
            if !changed_paths.is_empty() {
                let _p = crate::util::prof::probe(crate::util::prof::PATHS);
                engine.on_paths(&changed_paths, now);
                responsive_until = now + 2000;
            }
            let _p = crate::util::prof::probe(crate::util::prof::POLL);
            engine.poll_hot(now);
            drop(_p);
            if engine.has_backlog() {
                engine.poll_backlog(now);
            }
        }
        if check_notices {
            last_notice_scan = now;
            process_notices(&mut engine, &notifications_dir, now);
        }
        if !engine.paused { engine.advance(now); }
        engine.ledger.maybe_save(now);
        engine.costs.save(now, false);

        // Live session readings publish immediately; background reads also catch
        // account changes made elsewhere and resets while no task is visible.
        let view = {
            let _p = crate::util::prof::probe(crate::util::prof::VIEW);
            engine.view(now)
        };
        let agy_active = view.tasks.iter().any(|t| {
            t.source == engine::Source::Antigravity && matches!(t.status, "active" | "waiting" | "listening")
        });
        if agy_active && !agy_was_active {
            agy_next = agy_next.min(now.max(agy_last + 5_000));
        }
        agy_was_active = agy_active;
        if !engine.paused && !agy_request.running && now >= agy_next && engine.settings.sources.antigravity {
            let ticket = agy_request.start();
            agy_last = now;
            agy_next = now + if agy_active { 8_000 } else { 120_000 };
            let tx = self_tx.clone();
            let home = paths.home.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Command::AntigravityQuota(ticket, engine::antigravity_quota::read(&home)));
            });
        }
        let codex_enabled = engine.settings.sources.codex_account();
        let codex_active = view.tasks.iter().any(|t| t.source.quota_source(&t.provider, t.profile) == Some(engine::Source::Codex) && matches!(t.status, "active" | "waiting" | "listening"));
        if codex_active { official_next = official_next.min(official_last + 30_000); }
        if let Some(q) = view.account.codex {
            for reset in q.windows.iter().flatten().filter_map(|w| w.reset_at) {
                official_next = official_next.min(reset.saturating_add(500).max(official_last + 5_000));
            }
        }
        let dsh_active = engine.dsh_recently_active(now) || view.tasks.iter().any(|t|
            t.source.quota_source(&t.provider, t.profile) == Some(engine::Source::Dsh) && matches!(t.status, "active" | "waiting" | "listening"));
        if dsh_active && now >= balance_retry_after {
            balance_next = balance_next.min(balance_last + 5_000);
        }
        let latest_dsh_usage = view.tasks.iter()
            .filter(|t| t.source.quota_source(&t.provider, t.profile) == Some(engine::Source::Dsh))
            .map(|t| t.last_usage_at)
            .max()
            .unwrap_or(time::MIN);
        if latest_dsh_usage > dsh_usage_seen && now >= balance_retry_after {
            dsh_usage_seen = latest_dsh_usage;
            balance_next = balance_next.min((now + 1_000).max(balance_last + 5_000));
        }
        if last_view.as_ref().is_some_and(|previous| previous.tasks.iter().any(|t|
            t.source.quota_source(&t.provider, t.profile) == Some(engine::Source::Dsh) && t.status == "active"
                && !view.tasks.iter().any(|next| next.key == t.key && next.status == "active"))) {
            balance_next = balance_next.min((now + 2_000).max(balance_last + 5_000));
        }
        // A supplied key enables balance reads: 5s while active, 60s idle,
        // with a short debounced read when a DSH turn settles.
        if !engine.paused && engine.settings.sources.deepseek_account()
            && !balance_request.running && now >= balance_next && now >= balance_retry_after {
            balance_next = now + if dsh_active { 5_000 } else { 60_000 };
            if let Some(key) = crate::secrets::load_deepseek_key(&paths) {
                let ticket = balance_request.start();
                balance_last = now;
                let tx = self_tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Command::DshBalance(ticket, engine::dsh_balance::fetch(&key)));
                });
            }
        }
        if !engine.paused && !official_request.running && now >= official_next && codex_enabled {
            let ticket = official_request.start();
            official_last = now;
            official_next = now + if codex_active { 30_000 } else { 2 * 60 * 1000 };
            let tx = self_tx.clone();
            let home = paths.codex_home.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Command::Official(ticket, allowance::read(home)));
            });
        }

        let locale = catalog.settings_locale(&engine.settings.language);
        let quota_value = quota.build(&engine.settings, &locale, &view.account);
        publisher.publish(&registry_path, engine.registry_tasks(now), quota_value, now);

        let differs = last_view.as_ref().is_none_or(|previous| view_changed(previous, &view));
        if differs {
            if last_view.as_ref().is_none_or(|p| p.tasks.len() != view.tasks.len() || p.overall_status != view.overall_status) {
                crate::util::log::write(format!(
                    "view: tasks={} overall={} display={} scanned={}",
                    view.tasks.len(),
                    view.overall_status,
                    view.display.is_some(),
                    view.initial_scan_complete
                ));
            }
            *shared.view.lock().unwrap() = Arc::new(view.clone());
            last_view = Some(view);
            responsive_until = responsive_until.max(now + 2000);
            notify();
        }
    }
}

fn view_changed(previous: &View, view: &View) -> bool {
    previous.ledger != view.ledger
        || previous.tasks != view.tasks
        || previous.overall_status != view.overall_status
        || previous.display != view.display
        || previous.account != view.account
        || previous.paused != view.paused
        || previous.initial_scan_complete != view.initial_scan_complete
}

fn process_notices(engine: &mut Engine, dir: &std::path::Path, now: i64) {
    for incoming in notices::read_inbox(dir) {
        if !engine.settings.notices.enabled || !(0..=60_000).contains(&now.saturating_sub(incoming.created_ms)) {
            crate::util::fsx::remove_quietly(&incoming.path);
            continue;
        }
        let recipe = if engine.settings.notices.permission == "expressive" {
            incoming.animation.as_ref().and_then(|a| notices::parse_recipe(a, &engine.settings.notices.color))
        } else {
            None
        };
        if engine.accept_notice(incoming.task_number, incoming.agent, incoming.created_ms, incoming.message, recipe, now).is_some() {
            crate::util::fsx::remove_quietly(&incoming.path);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn previous_account_replies_cannot_finish_a_new_read() {
        let mut request = super::Request::default();
        let old = request.start();
        request.invalidate();
        assert!(!request.finish(old));
        let new = request.start();
        assert!(!request.finish(old));
        assert!(request.running);
        assert!(request.finish(new));
        assert!(!request.running);
    }
    use super::*;

    #[test]
    fn publishes_account_updates_without_visible_tasks() {
        let pending = View::default();
        let mut ready = pending.clone();
        ready.account.dsh_balance = Some("CNY 12.34".into());
        ready.account.dsh_at = Some(1000);
        assert!(view_changed(&pending, &ready));
        assert!(!view_changed(&ready, &ready));

        let mut failed = ready.clone();
        failed.account.dsh_failure = Some("network");
        assert!(view_changed(&ready, &failed));
        assert!(view_changed(&failed, &ready));
        assert!(view_changed(&ready, &pending));

        let mut refreshed = ready.clone();
        refreshed.account.dsh_at = Some(2000);
        assert!(view_changed(&ready, &refreshed));

        let mut codex = pending.clone();
        codex.account.codex = crate::engine::quota::Allowance::parse(&serde_json::json!({
            "primary":{"window_minutes":300,"used_percent":39},
            "secondary":{"window_minutes":10080,"used_percent":22}
        }),3000);
        assert!(view_changed(&pending, &codex));
    }
}
