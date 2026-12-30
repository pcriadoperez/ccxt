//! The same backtest as bench/backtest.ts: a moving average cross over 20,000 candles.
use harness_engine::strategies::{BacktestInput, run_backtest};
use harness_engine::types::*;
use harness_engine::markets::Candle;
use std::collections::HashMap;
use std::time::Instant;

const CODE: &str = r#"function sma(c, n) { let s = 0; for (let i = c.length - n; i < c.length; i++) s += c[i].close; return s / n; }
function onTick(ctx) { const c = ctx.data.c; if (c.length < 50) return; const f = sma(c, 10), g = sma(c, 50), held = ctx.accounts.P.balances.A?.free ?? 0;
  if (f > g && !held) return { orders: [{ account: 'P', symbol: 'A/USDT', side: 'buy', type: 'market', amount: 10 }] };
  if (f < g && held) return { orders: [{ account: 'P', symbol: 'A/USDT', side: 'sell', type: 'market', amount: held }] }; }"#;

fn main() {
    const H: i64 = 3_600_000;
    let n = 20_000;
    let (t0, mut p, mut s) = ((now() - n * H) / H * H, 100.0f64, 7i64);
    let rows: Vec<Candle> = (0..n)
        .map(|i| {
            let o = p;
            s = s * 16807 % 2147483647;
            p *= 1.0 + (s as f64 / 2147483647.0 - 0.5) * 0.01;
            [(t0 + i * H) as f64, o, o.max(p) * 1.001, o.min(p) * 0.999, p, 10.0]
        })
        .collect();
    for _ in 0..3 {
        let t = Instant::now();
        let r = run_backtest(&BacktestInput {
            code: CODE.into(),
            inputs: vec![InputSpec { id: "c".into(), kind: Kind::Candles, exchange: "okx".into(), symbol: "A/USDT".into(), timeframe: Some("1h".into()), limit: None }],
            driver: "c".into(),
            series: HashMap::from([("c".into(), rows.clone())]),
            params: Obj::new(),
            timeframe: "1h".into(),
            fees: HashMap::new(),
            slippage_bps: 0.0,
            accounts: vec![("P".into(), "okx".into())],
        })
        .unwrap();
        println!("{} ms {}", t.elapsed().as_millis(), serde_json::to_value(&r).unwrap()["full"]);
    }
}
