//! Bounded background Codex allowance reads through `codex app-server`.
//! Session observations remain the fast path; these reads catch other clients
//! and resets without keeping a second app-server resident between polls.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub type Official = super::codex::Allowance;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Prefer the native CLI selected by the host, then Store and npm installs.
/// Ignore relative PATH entries so a project cannot supply the helper.
fn codex_binaries() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute()).map(|dir| dir.join("codex.exe")).filter(|p| p.is_file()));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let bin = PathBuf::from(local).join(r"OpenAI\Codex\bin");
        let mut versions: Vec<_> = std::fs::read_dir(&bin).into_iter().flatten().flatten()
            .map(|entry| entry.path().join("codex.exe"))
            .filter_map(|exe| Some((exe.metadata().ok()?.modified().ok()?, exe))).collect();
        versions.sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
        candidates.extend(versions.into_iter().map(|(_, p)| p));
        candidates.push(bin.join("codex.exe"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let npm = PathBuf::from(appdata).join(r"npm\node_modules\@openai\codex");
        let vendor = r"vendor\x86_64-pc-windows-msvc\bin\codex.exe";
        candidates.push(npm.join(r"node_modules\@openai\codex-win32-x64").join(vendor));
        candidates.push(npm.join(vendor));
    }
    candidates
}

pub fn read(codex_home: PathBuf) -> Option<Official> {
    // Stdio is the default, including on older CLIs that reject --stdio.
    let mut child = codex_binaries().into_iter().find_map(|binary| {
        if !binary.is_absolute() || !binary.is_file() { return None; }
        Command::new(binary)
            .arg("app-server")
            .env("CODEX_HOME", &codex_home)
            .env("CODEX_MONITOR_HUD_DISABLE_AUTO_START", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn().ok()
    })?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(root) = serde_json::from_str::<Value>(&line)
                && matches!(root.get("id").and_then(Value::as_i64), Some(1 | 2))
            {
                let done = root["id"] == 2;
                if tx.send(root).is_err() || done { return; }
            }
        }
    });
    let result = (|| {
        let deadline = Instant::now() + Duration::from_secs(20);
        let init = serde_json::json!({"method":"initialize","id":1,"params":{
            "clientInfo":{"name":"agent-monitor-hud","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"optOutNotificationMethods":["account/updated","account/rateLimits/updated"]}}});
        writeln!(stdin, "{init}").ok()?;
        stdin.flush().ok()?;
        let initialized = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
        initialized.get("result")?;
        let requests = br#"{"method":"initialized","params":{}}
{"method":"account/rateLimits/read","id":2,"params":{}}
"#;
        stdin.write_all(requests).ok()?;
        stdin.flush().ok()?;
        let response = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
        parse(&response)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn parse(root: &Value) -> Option<Official> {
    if root.get("id")?.as_i64()? != 2 {
        return None;
    }
    let result = root.get("result")?;
    let legacy = result.get("rateLimits");
    let limits = match result.get("rateLimitsByLimitId").and_then(Value::as_object) {
        Some(buckets) if !buckets.is_empty() => buckets.iter()
            .find(|(id, _)| id.eq_ignore_ascii_case("codex"))
            .map(|(_, value)| value)
            .or_else(|| legacy.filter(|v| v.get("limitId").and_then(Value::as_str)
                .is_some_and(|id| id.eq_ignore_ascii_case("codex"))))?,
        _ => legacy?,
    };
    let mut reading = Official::parse(limits, crate::util::time::now_ms())?;
    reading.reset_credits = result.pointer("/rateLimitResetCredits/availableCount")
        .and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    Some(reading)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_codex_bucket_and_keeps_missing_windows_unavailable() {
        let legacy = json!({"id":2,"result":{"rateLimits":{"primary":{"usedPercent":11,"windowDurationMins":300},"secondary":{"usedPercent":8,"windowDurationMins":10080}}}});
        let reading = parse(&legacy).unwrap();
        assert_eq!((reading.five_hour(), reading.weekly()), (Some(89.0), Some(92.0)));
        let mapped = json!({"id":2,"result":{"rateLimits":{"limitId":"gpt-reserve","primary":{"usedPercent":99,"windowDurationMins":300}},
            "rateLimitsByLimitId":{"codex":{"limitId":"codex","primary":{"usedPercent":25,"windowDurationMins":300},"secondary":null}}}});
        let reading = parse(&mapped).unwrap();
        assert_eq!((reading.five_hour(), reading.weekly()), (Some(75.0), None));
        assert!(parse(&json!({"id":2,"result":{"rateLimits":{"limitId":"gpt-reserve"}}})).is_none());
        assert!(parse(&json!({"id":2,"error":{"code":-1}})).is_none());
        let reserve = json!({"primary":{"windowDurationMins":300,"usedPercent":99}});
        assert!(parse(&json!({"id":2,"result":{"rateLimits":reserve, "rateLimitsByLimitId":{"gpt-reserve":reserve}}})).is_none());
        let weekly = json!({"primary":{"windowDurationMins":10080,"usedPercent":0}});
        let response = json!({"id":2, "result":{"rateLimits":reserve,
            "rateLimitsByLimitId":{"codex":weekly, "gpt-reserve":reserve},
            "rateLimitResetCredits":{"availableCount":2,"credits":[]}}});
        let q = parse(&response).unwrap();
        assert_eq!((q.weekly(),q.five_hour(),q.reset_credits),(Some(100.0),None,Some(2)));
    }
}
