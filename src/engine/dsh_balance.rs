//! DeepSeek account balance through the official `GET /user/balance` endpoint
//! (WinHTTP, system proxy settings). Only the user-provided API key is sent,
//! only to api.deepseek.com; the response is reduced to currency and amounts.

use serde_json::Value;
use windows::core::w;

#[derive(Clone, Debug, PartialEq)]
pub struct Balance {
    // The API can return more than one wallet. Keep their units separate.
    cny: Option<f64>,
    usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// 401/403: the key is wrong or revoked.
    Unauthorized,
    Network,
    Unexpected,
}

pub fn parse(body: &str) -> Result<Balance, Failure> {
    let doc: Value = serde_json::from_str(body).map_err(|_| Failure::Unexpected)?;
    let infos = doc.get("balance_infos").and_then(Value::as_array).ok_or(Failure::Unexpected)?;
    let wallet = |currency: &str| {
        infos.iter().filter(|entry| entry["currency"] == currency)
            .filter_map(|entry| entry.get("total_balance"))
            .filter_map(|value| value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()))
            .find(|n| n.is_finite())
    };
    let balance = Balance { cny: wallet("CNY"), usd: wallet("USD") };
    if balance.cny.is_none() && balance.usd.is_none() { return Err(Failure::Unexpected); }
    Ok(balance)
}

pub fn fetch(api_key: &str) -> Result<Balance, Failure> {
    let headers = format!("Authorization: Bearer {}\r\nAccept: application/json\r\nCache-Control: no-cache\r\n", api_key.trim());
    let (status, body) = crate::util::http::get(w!("api.deepseek.com"), w!("/user/balance"), &headers).map_err(|_| Failure::Network)?;
    match status { 200 => parse(&body), 401 | 403 => Err(Failure::Unauthorized), _ => Err(Failure::Unexpected) }
}

/// Short display string: `¥23.50` / `$4.20`.
pub fn format(balance: &Balance) -> String {
    match (balance.cny, balance.usd) {
        (Some(yuan), Some(dollars)) => format!("¥{yuan:.2} · ${dollars:.2}"),
        (Some(yuan), None) => format!("¥{yuan:.2}"),
        (None, Some(dollars)) => format!("${dollars:.2}"),
        _ => "--".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_official_shape() {
        let body = r#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}]}"#;
        let b = parse(body).unwrap();
        assert_eq!(b.cny, Some(110.0));
        assert_eq!(format(&b), "¥110.00");
        assert_eq!(parse("{}"), Err(Failure::Unexpected));
        for total in ["NaN", "inf", "missing"] {
            let body = serde_json::json!({"balance_infos":[{"currency":"USD","total_balance":total}]});
            assert_eq!(parse(&body.to_string()), Err(Failure::Unexpected));
        }
        let zero = parse(r#"{"balance_infos":[{"currency":"USD","total_balance":"0"}]}"#).unwrap();
        assert_eq!(format(&zero), "$0.00");
        let both = parse(r#"{"balance_infos":[{"currency":"USD","total_balance":4.2},{"currency":"CNY","total_balance":"0"}]}"#).unwrap();
        assert_eq!(format(&both), "¥0.00 · $4.20");
        assert!(parse(r#"{"balance_infos":[{"total_balance":555}]}"#).is_err());
    }

    /// Network check: an invalid key must come back as Unauthorized.
    #[test]
    #[ignore]
    fn live_invalid_key_is_unauthorized() {
        assert_eq!(fetch("sk-agent-monitor-hud-invalid-test-key-0000"), Err(Failure::Unauthorized));
    }
}
