use super::*;
use serde_json::json;
use std::fs;
use std::io::Write;

struct Sandbox(HudPaths);
impl std::ops::Deref for Sandbox {
    type Target = HudPaths;
    fn deref(&self) -> &HudPaths {
        &self.0
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0.home);
    }
}
fn isolated(name: &str) -> (Engine, Sandbox, i64) {
    let root = std::env::temp_dir().join(format!(
        "hud-test-{name}-{}-{}",
        std::process::id(),
        time::now_ms()
    ));
    fs::create_dir(&root).unwrap();
    let p = HudPaths {
        plugin_root: root.clone(),
        state_root: root.join("state"),
        config_path: root.join("settings.json"),
        home: root.clone(),
        codex_home: root.join("codex"),
        deepseek_home: root.join("deepseek"),
        dsh_root: root.join("dsh"),
    };
    for d in [
        &p.state_root,
        &p.codex_home.join("sessions"),
        &dsh::sessions_dir(&p.dsh_root),
    ] {
        fs::create_dir_all(d).unwrap();
    }
    (
        Engine::new(p.clone(), Settings::from(&crate::config::defaults())),
        Sandbox(p),
        time::now_ms(),
    )
}
fn header(now: i64, i: usize, internal: bool) -> String {
    let src = if internal {
        json!({"subagent":"review"})
    } else {
        json!("vscode")
    };
    format!(
        "{}\n",
        json!({"type":"session_meta","timestamp":time::utc_iso(now),"payload":{"source":src,"id":format!("00000000-0000-0000-0000-{i:012}"),"cwd":"D:/Review","originator":"Codex Desktop","model_provider":"openai"}})
    )
}
fn event(now: i64, which: &str, amount: i64) -> String {
    let tok = json!({"input_tokens":amount-3,"cached_input_tokens":4,"output_tokens":3,"total_tokens":amount});
    let payload = if which == "token_count" {
        json!({"type":"token_count","info":{"total_token_usage":tok.clone(),"last_token_usage":tok,"model_context_window":400000},"rate_limits":{"limit_id":"codex","primary":{"used_percent":21.0,"window_minutes":300},"secondary":{"used_percent":4.0,"window_minutes":10080}}})
    } else {
        json!({"type":which,"turn_id":"turn1"})
    };
    format!(
        "{}\n",
        json!({"timestamp":time::utc_iso(now),"type":"event_msg","payload":payload})
    )
}
fn path(p: &HudPaths, i: usize) -> PathBuf {
    p.codex_home.join(format!(
        "sessions/rollout-2026-12-18T11-00-00-00000000-0000-0000-0000-{i:012}.jsonl"
    ))
}
fn append(path: &Path, text: &str) {
    fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}
fn checkpoint(now: i64, amount: i64) -> String {
    let b = json!({"uncachedInputTokens":amount-3,"outputTokens":3});
    json!({"record":{"identity":{"createdAt":now,"cwd":"D:/Review"},"rows":{
        "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}},
        "userQuestions":{"val":{"questions":{"active":[{"state":"open"}]}}},
        "tokenUsage":{"val":{"totals":b.clone(),"last":{"buckets":b}}},
        "timeContext":{"val":{"lastMessageTime":now}},
        "modelSelection":{"val":{"lastUsed":{"model":"deepseek-flash","provider":"deepseek-account"}}}
    }}}).to_string()
}

#[test]
fn attaching_during_any_turn_record_matches_an_uninterrupted_write() {
    for which in ["task_started", "token_count", "task_complete"] {
        let (mut e, p, n) = isolated(which);
        let f = path(&p, 1);
        let mut pre = header(n, 1, false);
        if which != "task_started" {
            pre += &event(n, "task_started", 0);
        }
        let line = event(n, which, 15);
        let split = line.len() / 2;
        fs::write(&f, pre + &line[..split]).unwrap();
        e.full_scan(n);
        append(&f, &line[split..]);
        e.poll_hot(n + 250);
        e.advance(n + 250);
        let t = &e.tasks[&path_key(&f)];
        assert_eq!(t.turn_open, which != "task_complete", "{which}");
        assert_eq!(
            e.view(n + 250).tasks.is_empty(),
            which == "task_complete",
            "{which}"
        );
        if which == "token_count" {
            assert_eq!(t.snapshot.as_ref().unwrap().task_total, 15);
        }
    }
}

#[test]
fn dsh_recovers_a_partial_checkpoint_and_tracks_archives_without_restart() {
    let (mut e, p, n) = isolated("dsh");
    let f = dsh::sessions_dir(&p.dsh_root).join("example.json");
    let line = checkpoint(n, 103);
    fs::write(&f, &line[..line.len() / 2]).unwrap();
    e.full_scan(n);
    assert!(e.view(n).tasks.is_empty());
    fs::write(&f, &line).unwrap();
    e.poll_hot(n + 100);
    e.advance(n + 100);
    let task = &e.view(n + 100).tasks[0];
    assert_eq!(task.status, "waiting");
    assert_eq!(task.snapshot.as_ref().unwrap().task_total, 103);
    let workspace = p.dsh_root.join("storages/workspace.json");
    fs::write(
        &workspace,
        r#"{"global":{"archivedSessionIds":["example"]}}"#,
    )
    .unwrap();
    e.on_paths(std::slice::from_ref(&workspace), n + 200);
    assert!(e.view(n + 200).tasks.is_empty());
    fs::write(&workspace, "{").unwrap();
    e.full_scan(n + 300);
    assert!(e.view(n + 300).tasks.is_empty());
    fs::write(&workspace, r#"{"global":{"archivedSessionIds":[]}}"#).unwrap();
    e.on_paths(&[workspace], n + 400);
    assert_eq!(e.view(n + 400).tasks[0].status, "waiting");
    fs::remove_file(&f).unwrap();
    e.poll_hot(n + 500);
    assert!(e.view(n + 500).tasks.is_empty());
}

#[test]
fn disabled_clients_in_a_shared_profile_do_not_feed_the_ledger() {
    let (mut e, p, n) = isolated("source");
    e.settings.sources.desktop = false;
    let f = path(&p, 1);
    fs::write(
        &f,
        header(n, 1, false) + &event(n, "task_started", 0) + &event(n, "token_count", 15),
    )
    .unwrap();
    e.full_scan(n);
    e.advance(n);
    assert!(e.view(n).tasks.is_empty());
    assert_eq!(e.ledger.view(n).today_tokens, 0);
    let mut s = e.settings.clone();
    s.sources.desktop = true;
    e.update_settings(s.clone());
    e.full_scan(n + 50);
    e.advance(n + 50);
    assert_eq!(e.view(n + 50).tasks.len(), 1);
    let baseline = e.ledger.view(n + 50).today_tokens;
    s.sources.desktop = false;
    e.update_settings(s);
    append(&f, &event(n + 500, "token_count", 65));
    e.on_paths(&[f], n + 500);
    e.poll_hot(n + 500);
    e.advance(n + 500);
    assert!(e.view(n + 500).tasks.is_empty());
    assert_eq!(e.ledger.view(n + 500).today_tokens, baseline);
}

#[test]
fn internal_fanout_preserves_task_capacity_and_numbers() {
    let (mut e, p, n) = isolated("workers");
    let mut group = vec![];
    for i in 1..=MAX_TASKS * 2 {
        let f = path(&p, i);
        fs::write(&f, header(n, i, true)).unwrap();
        group.push(f);
    }
    let real = path(&p, 200);
    fs::write(&real, header(n, 200, false) + &event(n, "task_started", 0)).unwrap();
    group.push(real);
    e.on_paths(&group, n);
    e.full_scan(n + 1000);
    e.advance(n + 1000);
    assert_eq!(e.tasks.len(), 1);
    assert_eq!(e.view(n + 1000).tasks[0].number, 1);
}

#[test]
fn a_drained_read_budget_does_not_keep_idle_polling_hot() {
    let (mut e, p, n) = isolated("pending");
    let chunk = " ".repeat(PER_TASK_BUDGET as usize - 1) + "\n";
    for i in 1..=GLOBAL_BUDGET as usize / PER_TASK_BUDGET as usize + 1 {
        let f = path(&p, i);
        fs::write(&f, header(n, i, false) + &event(n, "task_started", 0)).unwrap();
        e.on_paths(std::slice::from_ref(&f), n);
        append(&f, &chunk);
    }
    for i in 0..3 {
        e.poll_hot(n + i);
        e.poll_backlog(n + i);
    }
    assert!(!e.has_backlog());
    assert!(e.tasks.values().all(|t| t.reader.last_read_bytes == 0));
}

#[test]
fn account_snapshots_replace_all_windows_and_guard_only_known_periods() {
    let (mut engine, _p, n) = isolated("plans");
    engine.settings.quota.enabled = true;
    let catalog = crate::locale::Catalog::load(&engine.paths.plugin_root);
    let mut guard = registry::QuotaGuard::default();
    for (doc, expected) in [
        (
            json!({"primary":{"usedPercent":100,"windowDurationMins":300},"secondary":{"usedPercent":0,"windowDurationMins":10080}}),
            "handoff_now",
        ),
        (
            json!({"primary":{"usedPercent":0,"windowDurationMins":10080},"secondary":null}),
            "clear",
        ),
        (
            json!({"primary":{"usedPercent":100,"windowDurationMins":15},"secondary":null}),
            "unavailable",
        ),
        (
            json!({"primary":null,"secondary":null,"credits":{"unlimited":true}}),
            "unavailable",
        ),
    ] {
        engine.official_allowance = codex::Allowance::parse(&doc, n);
        let account = engine.view(n).account;
        let advisory = guard.build(&engine.settings, &catalog.zh, &account);
        assert_eq!(advisory["state"], expected);
    }
    assert!(engine.view(n + quota::MAX_AGE_MS).account.codex.is_none());
}

#[test]
fn notices_cannot_cross_clients_or_survive_task_number_reuse() {
    let (mut engine, p, n) = isolated("notice");
    let f = path(&p, 1);
    fs::write(&f, header(n, 1, false) + &event(n, "task_started", 0)).unwrap();
    engine.full_scan(n);
    assert_eq!(
        engine.accept_notice(Some(1), Source::Dsh, n, "review".into(), None, n),
        None
    );
    assert_eq!(
        engine.accept_notice(Some(1), Source::Codex, n - 1, "review".into(), None, n),
        None
    );
    assert_eq!(
        engine.accept_notice(Some(1), Source::Codex, n, "review".into(), None, n),
        Some(1)
    );
}

#[test]
fn user_visible_created_threads_own_workers_without_exposing_them() {
    let (_e, p, _now) = isolated("sqlite-activity");
    let db = p.home.join("threads.db");
    let writer = activity::Database::fixture(&db);
    for sql in [
        "CREATE TABLE threads(id TEXT, rollout_path TEXT, updated_at_ms INT, archived INT, thread_source TEXT)",
        "CREATE TABLE thread_spawn_edges(child_thread_id TEXT, parent_thread_id TEXT, status TEXT)",
        "INSERT INTO threads VALUES('root','r',10,0,'agent_created_thread'),('user','u',9,0,'user'),
          ('worker','w',11,0,'subagent'),('nested','n',12,0,'subagent'),('review','g',13,0,'guardian_review')",
        "INSERT INTO thread_spawn_edges VALUES ('worker','root','open'), ('nested','worker','open')"
    ] { writer.query(sql, |_| ()).unwrap(); }
    let visible = activity::recent_user_sessions(&db, 1, 64);
    assert_eq!(
        visible
            .iter()
            .map(|(a, _)| a.session_id.as_str())
            .collect::<Vec<_>>(),
        ["root", "user"]
    );
    let workers = activity::recent_workers(&db, 1, 64).unwrap();
    assert_eq!(workers.len(), 2);
    assert!(workers.iter().all(|w| w.root.session_id == "root"));
    writer
        .query("UPDATE threads SET archived=1 WHERE id='root'", |_| ())
        .unwrap();
    assert!(activity::recent_workers(&db, 1, 64).unwrap().is_empty());
}

#[test]
fn antigravity_rereads_corrected_tail_without_double_counting() {
    let (_e, p, _now) = isolated("sqlite-agy");
    let db = p.home.join("session.db");
    let writer = activity::Database::fixture(&db);
    let write = |sql| {
        writer.query(sql, |_| ()).unwrap();
    };
    write("CREATE TABLE steps(idx INTEGER PRIMARY KEY, step_type INT, status INT, metadata BLOB)");
    write("CREATE TABLE trajectory_metadata_blob(id TEXT, data BLOB)");
    write("CREATE TABLE gen_metadata(idx INTEGER PRIMARY KEY, data BLOB)");
    write("INSERT INTO gen_metadata VALUES(1,X'0A0718019A01024141')");
    write("INSERT INTO steps VALUES(0,14,3,X'3A020801'), (1,15,3,X'3A020802')");
    let mut reader = antigravity::Reader::default();
    let mut speed = speed::Tracker::default();
    let mut read = |r: &mut antigravity::Reader| {
        r.read(&db, None, 4000, &mut speed).unwrap();
        r.snapshot().map(|s| s.task_total)
    };
    assert_eq!(read(&mut reader), None);
    write("UPDATE steps SET metadata=X'3A0208024A060801100A1805' WHERE idx=1");
    assert_eq!(read(&mut reader), Some(15));
    assert_eq!(read(&mut reader), Some(15));
    assert_eq!(reader.model, "AA");
    write("UPDATE gen_metadata SET data=X'0A0718019A01024242' WHERE idx=1");
    write("UPDATE steps SET metadata=X'3A0208024A060801100A1808' WHERE idx=1");
    assert_eq!(read(&mut reader), Some(18));
    assert_eq!(reader.model, "BB");
    write("INSERT INTO steps VALUES(2,15,8,X'3A0208034A060801100A1806')");
    assert_eq!(read(&mut reader), Some(18));
    write("UPDATE steps SET status=3 WHERE idx=2");
    assert_eq!(read(&mut reader), Some(34));
    write("DELETE FROM steps WHERE idx=2");
    assert_eq!(read(&mut reader), Some(18));
}
