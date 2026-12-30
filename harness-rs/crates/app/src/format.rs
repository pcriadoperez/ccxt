//! How numbers and times are written.
use chrono::{Local, TimeZone};
use harness_engine::types::{now, sig};

pub fn commas(v: f64, digits: usize) -> String {
    let s = format!("{:.digits$}", v.abs());
    let (whole, rest) = s.split_once('.').map_or((s.as_str(), None), |(a, b)| (a, Some(b)));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(r) = rest {
        out.push('.');
        out += r;
    }
    if v < 0.0 && s.bytes().any(|b| (b'1'..=b'9').contains(&b)) { format!("−{out}") } else { out }
}

/// Fixed digits, but trailing zeros beyond `min` are dropped.
fn trimmed(v: f64, min: usize, max: usize) -> String {
    let mut s = commas(v, max);
    if let Some(dot) = s.find('.') {
        while s.ends_with('0') && s.len() - dot - 1 > min {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

pub fn usd(v: f64, digits: usize) -> String {
    let s = commas(v, digits);
    s.strip_prefix('−').map_or_else(|| format!("${s}"), |r| format!("−${r}"))
}
pub fn signed(v: f64, digits: usize, unit: &str) -> String {
    format!("{}{:.digits$}{unit}", if v > 0.0 { "+" } else if v < 0.0 { "−" } else { "" }, v.abs())
}
pub fn price(v: Option<f64>, digits: Option<usize>) -> String {
    let Some(v) = v.filter(|v| v.is_finite()) else { return "–".into() };
    let d = digits.unwrap_or(if v >= 10_000.0 { 1 } else if v >= 100.0 { 2 } else if v >= 1.0 { 3 } else if v >= 0.01 { 4 } else { 7 });
    trimmed(v, d.min(4), d)
}
/// Decimals the exchange itself uses in these prices, so neighbouring levels never look equal.
pub fn decimals(prices: impl Iterator<Item = f64>) -> usize {
    prices.map(|p| p.to_string().split_once('.').map_or(0, |(_, r)| r.len())).max().unwrap_or(0).min(8)
}
pub fn amount(v: f64) -> String {
    let a = v.abs();
    if a >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if a >= 1e5 {
        format!("{:.1}k", v / 1e3)
    } else {
        trimmed(sig(v, 5).parse().unwrap_or(v), 0, 6)
    }
}
pub fn number(v: f64) -> String {
    trimmed(sig(v, 6).parse().unwrap_or(v), 0, 3)
}
pub fn words(key: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in key.chars() {
        if c.is_ascii_uppercase() && before.is_ascii_lowercase() {
            out.push(' ');
        }
        out.push(if c == '_' { ' ' } else { c });
        before = c;
    }
    out.replace("Bps", "bps").replace("Pct", "%").replace("Usd", "$")
}
pub fn venue(id: &str) -> String {
    const NAMES: &[(&str, &str)] = &[("okx", "OKX"), ("kucoin", "KuCoin"), ("htx", "HTX"), ("mexc", "MEXC"), ("bitmex", "BitMEX"), ("bitmart", "BitMart"), ("bingx", "BingX"), ("cryptocom", "Crypto.com"), ("coinex", "CoinEx"), ("whitebit", "WhiteBIT"), ("lbank", "LBank")];
    NAMES.iter().find(|n| n.0 == id).map_or_else(|| id.chars().take(1).flat_map(char::to_uppercase).chain(id.chars().skip(1)).collect(), |n| n.1.into())
}
pub fn time(ms: i64, how: &str) -> String {
    Local.timestamp_millis_opt(ms).single().map(|t| t.format(how).to_string()).unwrap_or_default()
}
pub fn clock(ms: i64) -> String {
    time(ms, "%H:%M")
}
pub fn ago(ms: i64) -> String {
    match (now() - ms).max(0) / 1000 {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn numbers_read_as_in_the_electron_version() {
        assert_eq!(usd(-1234.5, 2), "−$1,234.50");
        assert_eq!(usd(1_000_000.0, 0), "$1,000,000");
        assert_eq!(signed(-1.255, 2, "%"), "−1.25%");
        assert_eq!(price(Some(87123.46), None), "87,123.5");
        assert_eq!(price(Some(0.00012346), None), "0.0001235");
        assert_eq!((price(Some(2.5), None), price(None, None)), ("2.500".into(), "–".into()));
        assert_eq!((amount(0.0123456), amount(1234567.0), amount(150.0)), ("0.012346".into(), "1.2M".into(), "150".into()));
        assert_eq!(words("netBps_maxUsd"), "net bps max $");
        assert_eq!(decimals([1.5, 2.25, 3.0].into_iter()), 2);
        assert_eq!((venue("okx"), venue("kraken")), ("OKX".into(), "Kraken".into()));
        assert_eq!(commas(-0.001, 2), "0.00");
    }
}
