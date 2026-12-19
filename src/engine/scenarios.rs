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

fn native_line(at: i64, thread: &str, turn: &str, model: &str) -> String {
    format!("{}\n", json!({
        "type":"token_usage_record", "timestamp":time::utc_iso(at),
        "payload":{"thread_id":thread,"turn_id":turn,"model":model,"response_id":format!("r-{at}"),
            "usage":{"input_tokens":97,"output_tokens":3},
            "thread_token_usage":{"input_tokens":97,"output_tokens":3,"total_tokens":100}}
    }))
}

#[test]
fn long_codex_turn_recovers_model_from_own_native_calls_without_double_counting() {
    let (mut e, p, now) = isolated("long-model");
    let file = path(&p, 1);
    let id = codex::session_id_from_path(&file);
    // A turn_context outside the reverse line budget, followed by ordinary
    // per-call usage and a replayed record belonging to a different thread.
    let body = header(now, 1, false)
        + &event(now, "task_started", 0)
        + "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.3-astra\"}}\n"
        + &"{\"type\":\"world_state\"}\n".repeat(8200)
        + &native_line(now, &id, "turn1", "gpt-6.3-astra")
        + &event(now, "token_count", 100)
        + &native_line(now + 10, &id, "turn1", "  ")
        + &native_line(now + 20, "another-thread", "turn1", "foreign")
        + "{\"type\":\"event_msg\",\"payload\":{\"type\":\"raw_response_completed\",\"guardian\":{\"model\":\"codex-auto-review\"}}}\n";
    fs::write(&file, body).unwrap();
    e.full_scan(now + 30);
    e.advance(now + 30);
    let view = e.view(now + 30);
    let s = view.tasks[0].snapshot.as_ref().unwrap();
    assert_eq!(s.model, "gpt-6.3-astra");
    assert_eq!(s.task_total, 100);
    assert!(s.cost_usd.is_some());
    assert_eq!(view.ledger.today_tokens, 100);
}

#[test]
fn native_switch_refreshes_display_before_totals_and_keeps_previous_cost() {
    let (mut e, p, now) = isolated("switch-model");
    let file = path(&p, 1);
    let id = codex::session_id_from_path(&file);
    fs::write(&file, header(now, 1, false)
        + &event(now, "task_started", 0)
        + "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.2-sol\"}}\n"
        + &event(now, "token_count", 100)).unwrap();
    e.full_scan(now);
    e.advance(now);
    let before = e.view(now).ledger;
    let response = native_line(now + 1000, &id, "turn1", "gpt-6.3-astra");
    let split = response.len() / 2;
    append(&file, &response[..split]);
    e.poll_hot(now + 1100);
    assert_eq!(e.view(now + 1100).tasks[0].snapshot.as_ref().unwrap().model, "gpt-6.2-sol");
    append(&file, &response[split..]);
    let restored = codex::hydrate(&file, now + 1000, &id).unwrap();
    assert_eq!(restored.model, "gpt-6.3-astra");
    assert_eq!(restored.usage_model, "gpt-6.2-sol");
    append(&file, &native_line(now + 1200, "foreign", "turn1", "other"));
    append(&file, &native_line(now + 1300, &id, "previous-turn", "stale"));
    append(&file, "{\"type\":\"turn_context\",\"payload\":{\"model\":\" \"}}\n");
    e.poll_hot(now + 1500);
    e.advance(now + 1500);
    let view = e.view(now + 1500);
    assert_eq!(view.tasks[0].snapshot.as_ref().unwrap().model, "gpt-6.3-astra");
    assert_eq!(view.tasks[0].workspace, "Review");
    assert_eq!(view.ledger.today_tokens, before.today_tokens);
    assert_eq!(view.ledger.today_cost, before.today_cost);
    assert_eq!(e.tasks[&path_key(&file)].snapshot.as_ref().unwrap().model, "gpt-6.2-sol");
    append(&file, &event(now + 1800, "token_count", 200));
    e.poll_hot(now + 1900);
    e.advance(now + 1900);
    assert_eq!(e.tasks[&path_key(&file)].snapshot.as_ref().unwrap().model, "gpt-6.3-astra");
    assert_eq!(e.ledger.view(now + 1900).today_tokens, 200);
}

#[test]
fn attaching_after_a_turn_switch_keeps_display_and_cost_labels_separate() {
    let (mut e, p, now) = isolated("switch-restart");
    let file = path(&p, 1);
    let id = codex::session_id_from_path(&file);
    let log = header(now, 1, false)
        + &event(now, "task_started", 0)
        + &native_line(now, &id, "turn1", "gpt-6.2-sol")
        + &event(now, "token_count", 100)
        + &event(now + 10, "task_complete", 0)
        + &event(now + 20, "task_started", 0).replace("turn1", "turn2")
        + "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.3-astra\",\"cwd\":\"D:/Review\"}}\n"
        + &native_line(now + 30, &id, "turn1", "late-old-response");
    fs::write(&file, log).unwrap();
    e.full_scan(now + 40);
    e.advance(now + 40);
    let view = e.view(now + 40);
    assert_eq!(view.tasks[0].snapshot.as_ref().unwrap().model, "gpt-6.3-astra");
    assert_eq!(view.display.as_ref().unwrap().model, "gpt-6.3-astra");
    assert_eq!(e.tasks[&path_key(&file)].snapshot.as_ref().unwrap().model, "gpt-6.2-sol");
    assert_eq!(view.ledger.today_tokens, 100);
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
fn indexed_model_is_display_only_and_cannot_override_a_local_response() {
    let (mut e, p, n) = isolated("model-index");
    let file = path(&p, 1);
    let id = codex::session_id_from_path(&file);
    let db = activity::Database::fixture(&p.codex_home.join("state_5.sqlite"));
    db.query("CREATE TABLE threads(id TEXT, rollout_path TEXT, updated_at_ms INT, archived INT, thread_source TEXT, model TEXT)", |_| ()).unwrap();
    let rollout = file.to_string_lossy().replace('\'', "''");
    db.query(&format!("INSERT INTO threads VALUES('{id}','{rollout}',{n},0,'user','gpt-6.3-astra')"), |_| ()).unwrap();
    fs::write(&file, header(n, 1, false) + &event(n, "task_started", 0) + &event(n, "token_count", 100)).unwrap();
    e.full_scan(n);
    e.advance(n);
    let view = e.view(n);
    let displayed = view.tasks[0].snapshot.as_ref().unwrap();
    assert_eq!(displayed.model, "gpt-6.3-astra");
    assert!(displayed.cost_usd.is_none());
    assert!(e.tasks[&path_key(&file)].snapshot.as_ref().unwrap().model.is_empty());
    let activity = e.tasks[&path_key(&file)].activity_reference();
    db.query("UPDATE threads SET model = NULL", |_| ()).unwrap();
    e.query_activity(n + 1);
    assert!(e.view(n + 1).tasks[0].snapshot.as_ref().unwrap().model.is_empty());
    assert_eq!(e.tasks[&path_key(&file)].activity_reference(), activity);
    append(&file, &native_line(n + 50, &id, "turn1", "gpt-6.2-sol"));
    e.poll_hot(n + 50);
    db.query("UPDATE threads SET model = 'gpt-6.3-astra'", |_| ()).unwrap();
    e.query_activity(n + 100);
    assert_eq!(e.view(n + 100).tasks[0].snapshot.as_ref().unwrap().model, "gpt-6.2-sol");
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
            .map(|(a, _, _)| a.session_id.as_str())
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

fn clock_call(at: i64, id: &str, duration: i64) -> String {
    format!(
        "{}\n",
        json!({"timestamp":time::utc_iso(at),"type":"response_item","payload":{
            "type":"function_call","status":"completed","name":"sleep","namespace":"clock",
            "arguments":json!({"duration_ms":duration}).to_string(),"call_id":id
        }})
    )
}

fn clock_output(at: i64, id: &str) -> String {
    format!(
        "{}\n",
        json!({"timestamp":time::utc_iso(at),"type":"response_item",
        "payload":{"type":"function_call_output","call_id":id,"output":"ignored"}})
    )
}

#[test]
fn persistent_sleep_survives_silence_and_wakes_on_the_matching_call() {
    let (mut e, p, n) = isolated("clock");
    let f = path(&p, 1);
    fs::write(&f, header(n, 1, false) + &event(n, "task_started", 0) + &event(n, "token_count", 100)).unwrap();
    e.full_scan(n);
    e.advance(n);
    let number = e.view(n).tasks[0].number;
    let start = n + 1000;
    append(&f, &clock_call(start, "sleep-1", 4 * 3_600_000));
    append(&f, &native_line(start + 1, "00000000-0000-0000-0000-000000000001", "turn1", "gpt-6.3-astra"));
    append(&f, &clock_output(start + 10, "unrelated"));
    e.poll_hot(start + 20);
    e.advance(start + 20);
    let later = start + 3 * 3_600_000;
    e.advance(later);
    let v = e.view(later);
    assert_eq!(v.overall_status, "sleeping");
    assert_eq!(v.tasks.len(), 1);
    assert_eq!(v.tasks[0].sleep_until, Some(start + 4 * 3_600_000));
    assert_eq!(v.tasks[0].snapshot.as_ref().unwrap().average_tps, Some(0.0));
    assert_ne!(v.tasks[0].attention_reason, "settled");
    assert_eq!(e.registry_tasks(later)[0].status, "sleeping");
    e.set_paused(true);
    assert_eq!(e.view(later).tasks[0].status, "paused");
    e.set_paused(false);
    e.full_scan(later);
    assert_eq!(e.view(later).tasks[0].status, "sleeping");
    let mut restart = Engine::new(p.0.clone(), e.settings.clone());
    restart.full_scan(later);
    assert_eq!(restart.view(later).tasks[0].sleep_until, Some(start + 4 * 3_600_000));
    let early = json!({"timestamp":time::utc_iso(later),"type":"event_msg","payload":{
        "type":"item_completed","item":{"type":"Extension","kind":"clock.sleep","id":"sleep-1","durationMs":14400000}
    }});
    append(&f, &format!("{early}\n"));
    e.poll_hot(later + 10);
    e.advance(later + 10);
    let v = e.view(later + 10);
    assert_eq!(v.tasks[0].number, number);
    assert_eq!(v.tasks[0].status, "active");
    assert_eq!(v.tasks[0].sleep_until, None);
    assert_eq!(v.tasks[0].snapshot.as_ref().unwrap().task_total, 100);
    assert!(codex::hydrate(&f, later + 10, "").unwrap().sleep.is_none());
    append(&f, &clock_call(later + 100, "next", 90000));
    append(&f, &clock_output(later + 120, "sleep-1"));
    restart.poll_hot(later + 150);
    assert_eq!(restart.view(later + 150).tasks[0].sleep_until, Some(later + 90100));
    append(&f, &clock_output(later + 200, "next"));
    restart.poll_hot(later + 300);
    assert_eq!(restart.view(later + 300).tasks[0].status, "active");
    assert!(!sleep::pending(&f, later + 300));
    let restored = codex::hydrate(&f, later + 300, "").unwrap();
    assert_eq!(restored.last_activity_at, Some(later + 200));
}

#[test]
fn sleep_stops_on_turn_boundaries_and_does_not_mask_running_tasks() {
    for end in ["turn_aborted", "task_complete", "task_started", "user_message"] {
        let (mut e, p, n) = isolated(end);
        let f = path(&p, 1);
        fs::write(&f, header(n, 1, false) + &event(n, "task_started", 0) + &clock_call(n, "a", 752000)).unwrap();
        fs::write(path(&p, 2), header(n, 2, false) + &event(n, "task_started", 0)).unwrap();
        e.full_scan(n);
        assert_eq!(e.view(n).overall_status, "active");
        assert_eq!(e.view(n).tasks.iter().filter(|t| t.status == "sleeping").count(), 1);
        append(&f, &event(n + 20, end, 0));
        e.poll_hot(n + 30);
        assert!(e.tasks[&path_key(&f)].sleep.is_none());
        assert!(!sleep::pending(&f, n + 30));
        assert!(codex::hydrate(&f, n + 30, "").unwrap().sleep.is_none());
    }
}

#[test]
fn sleep_deadline_is_bounded_and_never_guessed_from_silence() {
    let (mut e, p, n) = isolated("clock-bounds");
    let f = path(&p, 1);
    let prefix = header(n, 1, false) + &event(n, "task_started", 0);
    let mut body = prefix + &clock_call(n, "ordinary", 10000).replace("\"clock\"", "\"toolbox\"");
    for value in [-1, 0, 43_200_001, i64::MAX] {
        body.push_str(&clock_call(n, "bad", value));
    }
    fs::write(&f, body).unwrap();
    e.full_scan(n);
    assert!(!sleep::pending(&f, n));
    assert_eq!(e.view(n + 300_000).tasks[0].status, "idle");
    let call = clock_call(n + 310_000, "clock", 8000);
    append(&f, &call[..call.len() - 1]);
    e.poll_hot(n + 310_000);
    assert_ne!(e.view(n + 310_000).tasks[0].status, "sleeping");
    append(&f, "\n");
    e.poll_hot(n + 310_010);
    assert_eq!(e.view(n + 317_999).tasks[0].status, "sleeping");
    assert_ne!(e.view(n + 318_000).tasks[0].status, "sleeping");
    assert!(!sleep::pending(&f, n + 318_000));
    e.advance(n + 13 * 3_600_000);
    assert!(e.view(n + 13 * 3_600_000).tasks.is_empty());
}

#[test]
fn sleeping_parent_stays_active_while_a_nested_worker_runs() {
    let (mut e, p, n) = isolated("clock-workers");
    let root = path(&p, 1);
    let worker = path(&p, 2);
    let nested = path(&p, 3);
    let db = activity::Database::fixture(&p.codex_home.join("state_5.sqlite"));
    db.query(
        "CREATE TABLE threads(id TEXT, rollout_path TEXT, updated_at_ms INT, archived INT, thread_source TEXT)",
        |_| (),
    )
    .unwrap();
    db.query("CREATE TABLE thread_spawn_edges(child_thread_id TEXT, parent_thread_id TEXT, status TEXT)", |_| ())
        .unwrap();
    for (i, file) in [&root, &worker, &nested].into_iter().enumerate() {
        let id = codex::session_id_from_path(file);
        let rollout = file.to_string_lossy().replace('\'', "''");
        let source = if i == 0 { "user" } else { "subagent" };
        db.query(&format!("INSERT INTO threads VALUES('{id}','{rollout}',{n},0,'{source}')"), |_| ()).unwrap();
        fs::write(file, header(n, i + 1, i != 0) + &event(n, "task_started", 0) + &event(n, "token_count", 100))
            .unwrap();
        if i > 0 {
            let parent = codex::session_id_from_path(&path(&p, i));
            db.query(&format!("INSERT INTO thread_spawn_edges VALUES('{id}','{parent}','open')"), |_| ()).unwrap();
        }
    }
    append(&root, &clock_call(n, "parent", 660000));
    append(&worker, &clock_call(n, "worker", 240000));
    e.full_scan(n);
    let v = e.view(n);
    assert_eq!(v.tasks.len(), 1);
    assert_eq!(v.tasks[0].sleep_until, Some(n + 660000));
    assert_eq!(v.overall_status, "active");
    assert_eq!(v.tasks[0].status, "active");
    assert_eq!(v.tasks[0].snapshot.as_ref().unwrap().average_tps, Some(0.0));
    append(&nested, &event(n + 100, "task_complete", 0));
    e.full_scan_activity(n + 100);
    assert_eq!(e.view(n + 100).overall_status, "sleeping");
    append(&worker, &clock_output(n + 200, "worker"));
    e.full_scan_activity(n + 200);
    assert_eq!(e.view(n + 200).overall_status, "active");
    append(&worker, &event(n + 300, "turn_aborted", 0));
    e.full_scan_activity(n + 300);
    let v = e.view(n + 300);
    assert_eq!(v.overall_status, "sleeping");
    assert_eq!(v.tasks[0].sleep_until, Some(n + 660000));
    assert_eq!(v.tasks[0].snapshot.as_ref().unwrap().task_total, 100);
}
