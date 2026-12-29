//! Questions about several markets at once, shared by the AI's tools, the widgets and the panels.
use crate::compare::{Compared, compare};
use crate::markets::{Feed, Funding, Markets, spec};
use crate::types::*;
use crate::venue;
use anyhow::{Result, bail};
use futures::future::{join_all, try_join_all};
use serde::{Deserialize, Serialize};
use serde_json::{Value as J, json};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArbRow {
    pub symbol: String,
    pub buy: String,
    pub sell: String,
    pub ask: f64,
    pub bid: f64,
    pub gross_bps: f64,
    pub fees_bps: f64,
    pub net_bps: f64,
    pub size_usd: f64,
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArbVenue {
    pub exchange: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub bid: f64,
    pub ask: f64,
    pub fee_bps: f64,
    pub age_ms: i64,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Arbitrage {
    pub symbol: String,
    pub size_usd: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<ArbRow>,
    pub venues: Vec<ArbVenue>,
}

/// Best cross-exchange pair for a symbol from real book depth, after both taker fees.
pub async fn arbitrage(m: &Markets, symbol: &str, exchanges: &[String], size_usd: f64) -> Arbitrage {
    let one = |exchange: String| async move {
        let read = async {
            let market = m.market(&exchange, symbol).await?;
            let book = m.book(&exchange, symbol).await?;
            let deep = |levels: &[[f64; 2]]| {
                let (mut left, mut amount) = (size_usd, 0.0);
                for [p, s] in levels {
                    let cost = left.min(p * s * market.contract_size);
                    amount += cost / p;
                    left -= cost;
                    if left <= 1e-9 {
                        return Some(size_usd / amount);
                    }
                }
                None
            };
            let (Some(bid), Some(ask)) = (deep(&book.bids), deep(&book.asks)) else { bail!("book too thin for this size") };
            Ok(ArbVenue { bid, ask, fee_bps: market.taker * 10_000.0, age_ms: m.age(&spec(Kind::Book, &exchange, symbol)), ..Default::default() })
        }.await;
        let v = read.unwrap_or_else(|e: anyhow::Error| ArbVenue { error: Some(cut(&e.to_string(), 120)), ..Default::default() });
        ArbVenue { exchange: exchange.clone(), ..v }
    };
    let venues = join_all(exchanges.iter().cloned().map(one)).await;
    let ok: Vec<&ArbVenue> = venues.iter().filter(|v| v.error.is_none() && v.age_ms < 15_000).collect();
    let mut best: Option<ArbRow> = None;
    for buy in &ok {
        for sell in ok.iter().filter(|s| s.exchange != buy.exchange) {
            let gross_bps = (sell.bid / buy.ask - 1.0) * 10_000.0;
            let fees_bps = buy.fee_bps + sell.fee_bps;
            if best.as_ref().is_none_or(|b| gross_bps - fees_bps > b.net_bps) {
                best = Some(ArbRow { symbol: symbol.into(), buy: buy.exchange.clone(), sell: sell.exchange.clone(), ask: buy.ask, bid: sell.bid, gross_bps, fees_bps, net_bps: gross_bps - fees_bps, size_usd });
            }
        }
    }
    Arbitrage { symbol: symbol.into(), size_usd, best, venues }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct FundingRow {
    pub exchange: String,
    pub symbol: String,
    #[serde(flatten)]
    pub rate: Option<Funding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn funding(m: &Markets, exchanges: &[String], symbols: &[String]) -> Vec<FundingRow> {
    let pairs = exchanges.iter().flat_map(|e| symbols.iter().map(move |s| (e, s)));
    let mut rows = join_all(pairs.map(|(e, s)| async move {
        let row = FundingRow { exchange: e.clone(), symbol: s.clone(), ..Default::default() };
        match m.funding_rate(e, s).await {
            Ok(rate) => FundingRow { rate: Some(rate), ..row },
            Err(why) => FundingRow { error: Some(cut(&why.to_string(), 100)), ..row },
        }
    })).await;
    let size = |r: &FundingRow| r.rate.as_ref().map_or(-1.0, |f| f.annual_pct.abs());
    rows.sort_by(|a, b| size(b).total_cmp(&size(a)));
    rows
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MarketRef {
    pub exchange: String,
    pub symbol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 24))]
    pub label: Option<String>,
}

pub async fn compare_markets(m: &Markets, list: &[MarketRef], timeframe: &str) -> Result<Compared> {
    if !(2..=4).contains(&list.len()) {
        bail!("Compare 2 to 4 markets.");
    }
    let read = try_join_all(list.iter().map(|x| async move {
        m.market(&x.exchange, &x.symbol).await?;
        let s = InputSpec { timeframe: Some(timeframe.into()), ..spec(Kind::Candles, &x.exchange, &x.symbol) };
        let label = x.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| x.symbol.split('/').next().unwrap_or("").into());
        match m.read(&s).await? {
            Feed::Candles(c) => Ok((label, c)),
            _ => bail!("no candles"),
        }
    })).await?;
    let last: Vec<(String, &[_])> = read.iter().map(|(l, c)| (l.clone(), &c[c.len().saturating_sub(300)..])).collect();
    compare(&last)
}

pub async fn prediction_search(m: &Markets, exchange: &str, query: &str) -> Result<J> {
    if !venue::is_prediction(exchange) {
        bail!("{exchange} is not a prediction market. Use market_search for exchanges.");
    }
    let events = m.venue(exchange).await?.call("fetch_events", vec![ccxt::Value::from(json!({ "query": query, "limit": 20 }))]).await?;
    let open = |e: &J| -> Vec<J> {
        e["markets"].as_array().into_iter().flatten().filter(|m| m["active"] == true && m["resolved"] != true).take(12).map(|m| {
            let title = [&m["title"], &m["info"]["question"], &m["market"]].into_iter().find_map(J::as_str).unwrap_or_default();
            let outcomes: Vec<J> = m["outcomes"].as_array().into_iter().flatten().map(|o| json!({ "outcome": o["outcome"], "label": o["label"] })).collect();
            json!({ "title": cut(title, 160), "outcomes": outcomes, "ends": m["expiryDatetime"] })
        }).collect()
    };
    let found: Vec<J> = events.as_array().into_iter().flatten().map(|e| (e, open(e))).filter(|(_, m)| !m.is_empty()).take(5).map(|(e, markets)| {
        json!({ "title": cut(e["title"].as_str().unwrap_or(""), 200), "ends": markets[0]["ends"], "markets": markets })
    }).collect();
    Ok(found.into())
}

/// (symbol, what it is) pairs for a search box.
pub async fn market_search(m: &Markets, exchange: &str, query: &str) -> Result<Vec<(String, String)>> {
    if venue::is_prediction(exchange) {
        let events = prediction_search(m, exchange, query).await?;
        let mut out = vec![];
        for x in events.as_array().into_iter().flatten().flat_map(|e| e["markets"].as_array().into_iter().flatten()) {
            for o in x["outcomes"].as_array().into_iter().flatten() {
                out.push((o["outcome"].as_str().unwrap_or("").to_string(), format!("{}: {}", x["title"].as_str().unwrap_or(""), o["label"].as_str().unwrap_or(""))));
            }
        }
        return Ok(out);
    }
    let v = m.venue(exchange).await?;
    let q = query.to_uppercase();
    let mut found: Vec<_> = v.markets.values().filter(|x| x.active && x.symbol.contains(&q)).collect();
    found.sort_by_key(|x| x.symbol.len());
    Ok(found.into_iter().take(30).map(|x| (x.symbol.clone(), x.kind.clone())).collect())
}
