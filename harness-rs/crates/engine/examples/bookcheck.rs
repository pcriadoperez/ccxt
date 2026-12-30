//! engine: updates the app's own market layer delivers. direct: ccxt-pro called by name.
use std::time::{Duration, Instant};
use harness_engine::{markets::{Markets, Feed, spec}, types::Kind, venue};
use ccxt::Value;
fn main() { tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_stack_size(64 << 20).enable_all().build().unwrap().block_on(run()) }
fn check(b: &[f64], a: &[f64]) -> (bool, bool) {
    (b.windows(2).any(|w| !(w[1] < w[0])) || a.windows(2).any(|w| !(w[1] > w[0])), matches!((b.first(), a.first()), (Some(x), Some(y)) if x >= y))
}
async fn run() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    venue::quiet_panics();
    let mode = std::env::args().nth(1).unwrap();
    let list = [("kraken","BTC/USD"),("kraken","ETH/USD"),("okx","BTC/USDT"),("kucoin","BTC/USDT"),("bitget","BTC/USDT"),("coinbase","BTC/USD"),("gate","BTC/USDT")];
    let m = Markets::new();
    let only = std::env::args().nth(2);
    let jobs = list.into_iter().filter(|(i, s)| only.as_ref().is_none_or(|o| *o == format!("{i}:{s}"))).collect::<Vec<_>>().into_iter().map(|(id, s)| { let (m, mode) = (m.clone(), mode.clone()); tokio::spawn(async move {
        let (mut n, mut bad, mut crossed, mut err, mut first) = (0, 0, 0, String::new(), String::new());
        let start = Instant::now();
        let end = start + Duration::from_secs(45);
        if mode == "engine" {
            let mut l = m.listen(&spec(Kind::Book, id, s));
            while let Ok(ok) = tokio::time::timeout_at(end.into(), l.changed()).await {
                if !ok { break }
                if let Some(Feed::Book(b)) = l.value() { n += 1; let (x, y) = check(&b.bids.iter().map(|l| l[0]).collect::<Vec<_>>(), &b.asks.iter().map(|l| l[0]).collect::<Vec<_>>()); bad += x as i32; crossed += y as i32; }
                if let Some(e) = l.error() { err = e }
            }
            if let Some(e) = l.error() { err = e }
        } else {
            let none = Default::default();
            let mut ex = venue::create(id, &none, true).await.unwrap();
            while Instant::now() < end {
                match tokio::time::timeout(Duration::from_secs(25), ex.call("watch_order_book", vec![Value::from(s)])).await {
                    Err(_) => { err = "timeout".into(); break }
                    Ok(Err(e)) => { err = format!("{e:?}").chars().take(200).collect(); break }
                    Ok(Ok(v)) => { n += 1; let b = ccxt::types::OrderBook::from_value(v);
                        let (bi, a): (Vec<f64>, Vec<f64>) = (b.bids.iter().map(|l| l[0]).collect(), b.asks.iter().map(|l| l[0]).collect());
                        let (x, y) = check(&bi, &a); bad += x as i32; crossed += y as i32;
                        if x && first.is_empty() { if let Some(i) = bi.windows(2).position(|w| !(w[1] < w[0])) { first = format!("bids[{i}..]={:?}", &bi[i..bi.len().min(i + 3)]) } else if let Some(i) = a.windows(2).position(|w| !(w[1] > w[0])) { first = format!("asks[{i}..]={:?}", &a[i..a.len().min(i + 3)]) } } }
                }
            }
        }
        println!("{mode} {id} {s} updates {n} unsorted {bad} crossed {crossed} {err} {first}");
    })}).collect::<Vec<_>>();
    for j in jobs { let _ = j.await; }
    let t = std::fs::read_to_string("/proc/self/stat").unwrap(); let f: Vec<&str> = t.split(' ').collect(); println!("cpu ticks (10 ms) user {} system {}", f[13], f[14]);
}
