use crate::host::{Host, Part};
use crate::markets::{Feed, Markets, spec};
use crate::mcp::Mcp;
use crate::store::{Store, uid};
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use chrono::{Local, NaiveTime, TimeDelta};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Cheap checks that run all the time, so the AI only wakes when there is something to think about.
pub struct Watches {
    all: Mutex<Vec<Watch>>,
    stops: Mutex<HashMap<String, CancellationToken>>,
    store: Arc<Store>,
    markets: Arc<Markets>,
    mcp: Arc<Mcp>,
    host: Arc<dyn Host>,
    fired: Box<dyn Fn(&Watch, &str, bool) + Send + Sync>,
    me: Weak<Watches>,
}

/// Whole words only, in any alphabet: "eth" must not match "method".
pub fn word_match<'a>(text: &str, words: &'a [String]) -> Option<&'a String> {
    words.iter().find(|w| {
        regex::Regex::new(&format!(r"(?iu)(^|[^\p{{L}}\p{{N}}]){}($|[^\p{{L}}\p{{N}}])", regex::escape(w))).is_ok_and(|r| r.is_match(text))
    })
}

impl Watches {
    pub fn new(store: Arc<Store>, markets: Arc<Markets>, mcp: Arc<Mcp>, host: Arc<dyn Host>, fired: Box<dyn Fn(&Watch, &str, bool) + Send + Sync>) -> Arc<Watches> {
        let all: Vec<Watch> = store.read("watches.json").unwrap_or_default();
        let me = Arc::new_cyclic(|me| Watches { all: Mutex::new(all.clone()), stops: Default::default(), store, markets, mcp, host, fired, me: me.clone() });
        all.into_iter().for_each(|w| me.arm(w));
        me
    }

    pub fn all(&self) -> Vec<Watch> {
        self.all.lock().unwrap().clone()
    }

    fn save(&self) {
        self.store.write("watches.json", &*self.all.lock().unwrap());
        self.host.changed(Part::Watches);
    }

    pub async fn add(&self, mut w: Watch) -> Result<Watch> {
        match &w.condition {
            Condition::Price { exchange, symbol, .. } | Condition::Move { exchange, symbol, .. } => {
                self.markets.market(exchange, symbol).await?;
            }
            Condition::Daily { time } if NaiveTime::parse_from_str(time, "%H:%M").is_err() => bail!("Daily time must look like 08:30"),
            _ => {}
        }
        w.id = uid("watch");
        {
            let mut all = self.all.lock().unwrap();
            if all.len() >= 100 {
                bail!("100 watches is the limit. Remove some first.");
            }
            all.push(w.clone());
        }
        self.arm(w.clone());
        self.save();
        Ok(w)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        {
            let mut all = self.all.lock().unwrap();
            let i = all.iter().position(|w| w.id == id).ok_or_else(|| anyhow!("No watch {id}"))?;
            all.remove(i);
        }
        if let Some(t) = self.stops.lock().unwrap().remove(id) {
            t.cancel();
        }
        self.save();
        Ok(())
    }

    fn fire(&self, id: &str, text: &str, external: bool) {
        let watch = {
            let mut all = self.all.lock().unwrap();
            let Some(w) = all.iter_mut().find(|w| w.id == id) else { return };
            let cooldown = (w.cooldown_minutes.unwrap_or(15.0) * 60_000.0) as i64;
            let scheduled = matches!(w.condition, Condition::Every { .. } | Condition::Daily { .. });
            if !scheduled && w.last_fired.is_some_and(|t| now() - t < cooldown) {
                return;
            }
            w.last_fired = Some(now());
            w.clone()
        };
        (self.fired)(&watch, text, external);
        if watch.once {
            let _ = self.remove(id);
        } else {
            self.save();
        }
    }

    fn arm(&self, w: Watch) {
        if matches!(w.condition, Condition::News { .. }) {
            return;
        }
        let stop = CancellationToken::new();
        self.stops.lock().unwrap().insert(w.id.clone(), stop.clone());
        let Some(me) = self.me.upgrade() else { return };
        tokio::spawn(async move {
            tokio::select! {
                _ = stop.cancelled() => {}
                r = me.clone().watch(w.clone()) => if let Err(e) = r {
                    if let Some(x) = me.all.lock().unwrap().iter_mut().find(|x| x.id == w.id) {
                        x.error = Some(cut(&e.to_string(), 300));
                    }
                    me.host.changed(Part::Watches);
                }
            }
        });
    }

    async fn watch(self: Arc<Self>, w: Watch) -> Result<()> {
        match &w.condition {
            Condition::Price { exchange, symbol, op, value } => {
                let mut feed = self.markets.listen(&spec(Kind::Ticker, exchange, symbol));
                let mut armed = true;
                let mut latest = feed.value();
                loop {
                    if let Some(Feed::Ticker(t)) = latest {
                        let hit = if *op == Op::Above { t.last >= *value } else { t.last <= *value };
                        // Fire on the crossing, and once at the start if it is already true. Staying past the level is not news.
                        if hit && armed {
                            self.fire(&w.id, &format!("{symbol} on {exchange} is at {}, {op} {value}", t.last), false);
                        }
                        armed = !hit;
                    }
                    latest = feed.next().await;
                }
            }
            Condition::Move { exchange, symbol, pct, minutes } => {
                let mut feed = self.markets.listen(&spec(Kind::Ticker, exchange, symbol));
                let mut seen: VecDeque<(i64, f64)> = VecDeque::new();
                loop {
                    let Some(Feed::Ticker(t)) = feed.next().await else { continue };
                    let at = now();
                    if seen.back().is_none_or(|b| at - b.0 > 1000) {
                        seen.push_back((at, t.last));
                    }
                    while seen.front().is_some_and(|f| f.0 < at - (minutes * 60_000.0) as i64) {
                        seen.pop_front();
                    }
                    let (low, high) = seen.iter().fold((t.last, t.last), |(l, h), s| (l.min(s.1), h.max(s.1)));
                    let (up, down) = ((t.last / low - 1.0) * 100.0, (t.last / high - 1.0) * 100.0);
                    let change = if up > -down { up } else { down };
                    if change.abs() >= *pct {
                        self.fire(&w.id, &format!("{symbol} on {exchange} moved {change:+.2}% within {minutes} min, now {}", t.last), false);
                    }
                }
            }
            Condition::Every { minutes } => loop {
                tokio::time::sleep(Duration::from_secs_f64(minutes.max(1.0) * 60.0)).await;
                self.fire(&w.id, &format!("Scheduled check, every {minutes} min"), false);
            },
            Condition::Daily { time } => {
                let at = NaiveTime::parse_from_str(time, "%H:%M")?;
                loop {
                    let current = Local::now();
                    let today = current.date_naive();
                    let next = [today, today + TimeDelta::days(1), today + TimeDelta::days(2)].iter().filter_map(|d| d.and_time(at).and_local_timezone(Local).earliest()).find(|t| *t > current).ok_or_else(|| anyhow!("no next time"))?;
                    // Short sleeps, so the clock is right again soon after the computer wakes up.
                    while Local::now() < next {
                        let left = (next - Local::now()).to_std().unwrap_or_default();
                        tokio::time::sleep(left.min(Duration::from_secs(60))).await;
                    }
                    self.fire(&w.id, &format!("Daily check at {time}"), false);
                }
            }
            Condition::Mcp { server, event, arguments } => {
                let me = self.clone();
                let id = w.id.clone();
                self.mcp.subscribe(server, event, arguments.clone(), move |text| me.fire(&id, text, true)).await
            }
            Condition::News { .. } => Ok(()),
        }
    }

    pub fn on_news(&self, items: &[NewsItem]) {
        for w in self.all() {
            let Condition::News { keywords } = &w.condition else { continue };
            for n in items {
                if let Some(word) = word_match(&format!("{} {}", n.title, n.summary), keywords) {
                    self.fire(&w.id, &format!("News matching \"{word}\": {} ({}). {} {}", n.title, n.source, n.summary, n.url), true);
                    break;
                }
            }
        }
    }

    pub fn close(&self) {
        self.stops.lock().unwrap().values().for_each(|t| t.cancel());
    }
}
