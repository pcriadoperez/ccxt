use crate::types::*;
use anyhow::Result;
use regex::{Captures, Regex};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const FEEDS: &[(&str, &str)] = &[
    ("CoinDesk", "https://www.coindesk.com/arc/outboundfeeds/rss/"),
    ("Cointelegraph", "https://cointelegraph.com/rss"),
    ("Decrypt", "https://decrypt.co/feed"),
    ("The Block", "https://www.theblock.co/rss.xml"),
];

fn plain(s: &str) -> String {
    static CDATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!\[CDATA\[(.*?)\]\]>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&(#x?[0-9a-f]+|\w+);").unwrap());
    let s = CDATA.replace_all(s, "$1");
    let s = TAG.replace_all(&s, " ");
    let s = ENTITY.replace_all(&s, |c: &Captures| {
        let e = &c[1];
        if let Some(n) = e.strip_prefix('#') {
            let code = if let Some(h) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { n.parse().ok() };
            return code.and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or(' ').to_string();
        }
        match e {
            "amp" => "&".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            "nbsp" => " ".into(),
            _ => c[0].to_string(),
        }
    });
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_feed(source: &str, xml: &str) -> Vec<NewsItem> {
    static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<item[\s>](.*?)</item>").unwrap());
    static FIELDS: LazyLock<[Regex; 4]> = LazyLock::new(|| ["link", "title", "description", "pubDate"].map(|t| Regex::new(&format!(r"(?s)<{t}(?:\s[^>]*)?>(.*?)</{t}>")).unwrap()));
    ITEM.captures_iter(xml).filter_map(|c| {
        let get = |i: usize| FIELDS[i].captures(&c[1]).map(|m| plain(&m[1])).unwrap_or_default();
        let (url, title) = (get(0), get(1));
        (!title.is_empty() && url.starts_with("https://")).then(|| NewsItem {
            id: url.clone(),
            source: source.into(),
            title: cut(&title, 300),
            url,
            summary: cut(&get(2), 500),
            time: chrono::DateTime::parse_from_rfc2822(&get(3)).map(|d| d.timestamp_millis()).unwrap_or_else(|_| now()),
        })
    }).collect()
}

#[derive(Default)]
pub struct News {
    items: Mutex<Vec<NewsItem>>,
    seen: Mutex<HashSet<String>>,
}

impl News {
    /// `on_items` gets new headlines. Those from before the app opened are not events, so the first call is empty.
    pub fn start(on_items: impl Fn(&[NewsItem]) + Send + Sync + 'static) -> Arc<News> {
        let me = Arc::new(News::default());
        let weak = Arc::downgrade(&me);
        tokio::spawn(async move {
            loop {
                let Some(news) = weak.upgrade() else { return };
                news.poll(&on_items).await;
                drop(news);
                tokio::time::sleep(Duration::from_secs(120)).await;
            }
        });
        me
    }

    async fn poll(&self, on_items: &(impl Fn(&[NewsItem]) + Send + Sync)) {
        let client = crate::http();
        let batches = futures::future::join_all(FEEDS.iter().map(|(name, url)| {
            let client = client.clone();
            async move {
                let r = client.get(*url).timeout(Duration::from_secs(15)).header("user-agent", "Mozilla/5.0 (compatible; feed reader)").send().await?.error_for_status()?;
                Ok::<_, anyhow::Error>(parse_feed(name, &r.text().await?))
            }
        })).await;
        let (first, fresh) = {
            let mut seen = self.seen.lock().unwrap();
            let first = seen.is_empty();
            (first, batches.into_iter().filter_map(Result::ok).flatten().filter(|n| seen.insert(n.id.clone())).collect::<Vec<_>>())
        };
        if fresh.is_empty() {
            return;
        }
        {
            let mut items = self.items.lock().unwrap();
            items.extend(fresh.iter().cloned());
            items.sort_by_key(|n| -n.time);
            items.truncate(300);
        }
        on_items(if first { &[] } else { &fresh });
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<NewsItem> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        self.items.lock().unwrap().iter().filter(|n| {
            let text = format!("{} {}", n.title, n.summary).to_lowercase();
            words.is_empty() || words.iter().any(|w| text.contains(w))
        }).take(limit).cloned().collect()
    }
}
