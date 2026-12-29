use crate::markets::Candle;
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    pub from: i64,
    pub to: i64,
    pub bars: usize,
    pub series: Vec<Series>,
    /// Each later series against the first.
    pub pairs: Vec<Pair>,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub label: String,
    pub change_pct: f64,
    #[serde(skip)]
    pub points: Vec<(i64, f64)>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Pair {
    pub label: String,
    pub against: String,
    pub correlation: f64,
    pub reading: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
}

fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma).powi(2);
        bb += (y - mb).powi(2);
    }
    if aa > 0.0 && bb > 0.0 { ab / (aa * bb).sqrt() } else { 0.0 }
}

/// Puts markets of any price on one scale (100 at the start) and measures how closely their moves match.
/// Correlation is of the change from candle to candle: two prices that both drift up look related when they are not.
pub fn compare(inputs: &[(String, &[Candle])]) -> Result<Compared> {
    let closes: Vec<HashMap<i64, f64>> = inputs.iter().map(|(_, c)| c.iter().map(|r| (r[0] as i64, r[4])).collect()).collect();
    let mut times: Vec<i64> = closes[0].keys().copied().filter(|t| closes.iter().all(|m| m.get(t).is_some_and(|v| *v > 0.0))).collect();
    times.sort_unstable();
    if times.len() < 20 {
        bail!("These markets only share {} candles. Try a longer timeframe or another exchange.", times.len());
    }
    let moves: Vec<Vec<f64>> = closes.iter().map(|m| times.windows(2).map(|w| (m[&w[1]] / m[&w[0]]).ln()).collect()).collect();
    let n = times.len() - 1;
    let warnings = inputs.iter().zip(&moves).filter(|(_, m)| m.iter().any(|r| r.abs() > 0.7))
        .map(|((l, _), _)| format!("{l} jumps by more than half in one candle. That may be a split or a new contract size, not a real move.")).collect();
    let first = &inputs[0].0;
    let pairs = inputs.iter().zip(&moves).skip(1).map(|((label, _), b)| {
        let a = &moves[0];
        let now = correlation(a, b);
        let noise = 2.0 / (n as f64).sqrt();
        let strength = match now.abs() {
            v if v < noise => "no measurable link",
            v if v < 0.3 => "a weak link",
            v if v < 0.6 => "a moderate link",
            _ => "a strong link",
        };
        // Several lags are tried, so a lead must clear a higher bar than one test would, and beat the same-candle link.
        let mut best = (0i64, 0.0f64);
        for lag in (1..=6usize).filter(|l| l + 20 < n) {
            for (value, sign) in [(correlation(&a[..n - lag], &b[lag..]), 1), (correlation(&b[..n - lag], &a[lag..]), -1)] {
                if value.abs() > best.1.abs() {
                    best = (lag as i64 * sign, value);
                }
            }
        }
        let leads = best.1.abs() > 3.3 / (n as f64).sqrt() && best.1.abs() > now.abs();
        Pair {
            label: label.clone(),
            against: first.clone(),
            correlation: now,
            reading: format!("{strength}{}", if now.abs() >= noise && now < 0.0 { ", in opposite directions" } else { "" }),
            lead: leads.then(|| format!("{} moves {} candle{} earlier ({:.2})", if best.0 > 0 { first } else { label }, best.0.abs(), if best.0.abs() > 1 { "s" } else { "" }, best.1)),
        }
    }).collect();
    let series = inputs.iter().zip(&closes).map(|((label, _), m)| {
        let start = m[&times[0]];
        Series { label: label.clone(), change_pct: (m[&times[n]] / start - 1.0) * 100.0, points: times.iter().map(|t| (*t, m[t] / start * 100.0)).collect() }
    }).collect();
    Ok(Compared { from: times[0], to: times[n], bars: times.len(), series, pairs, warnings })
}
