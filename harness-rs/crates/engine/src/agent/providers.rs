//! Two ways to talk to a model: Anthropic's own format and the OpenAI chat format that nearly everyone else accepts.
use crate::types::*;
use anyhow::{Result, anyhow};
use futures::StreamExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value as J, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: J,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: J,
    /// Set when the model's arguments were not valid JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResult {
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Raw {
    pub kind: ProviderKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub value: J,
}

/// One history format for every provider, so a conversation survives a change of model. `raw` keeps what the provider
/// itself sent (thinking blocks, reasoning details), because some models refuse a history with those removed.
/// History is append-only for the same reason, and because it keeps prompt caches valid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum Message {
    User {
        text: String,
    },
    Assistant {
        text: String,
        #[serde(default)]
        calls: Vec<ToolCall>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw: Option<Raw>,
    },
    Tool {
        results: Vec<ToolResult>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop { End, Tools, Length, Refusal }

#[derive(Clone, Debug)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub raw: Raw,
    pub usage: Usage,
    pub stop: Stop,
}
impl Reply {
    pub fn message(&self) -> Message {
        Message::Assistant { text: self.text.clone(), calls: self.calls.clone(), raw: Some(self.raw.clone()) }
    }
}

pub struct Request<'a> {
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolDef],
    pub on_text: &'a (dyn Fn(&str) + Send + Sync),
}

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProviderKind,
    pub base_url: &'static str,
    pub model: &'static str,
    pub key_url: &'static str,
    pub local: bool,
}
const fn preset(id: &'static str, name: &'static str, base_url: &'static str, model: &'static str, key_url: &'static str) -> Preset {
    Preset { id, name, kind: ProviderKind::Openai, base_url, model, key_url, local: false }
}
/// Presets for the settings page. Anything else that speaks the OpenAI chat format works as "custom".
pub const PRESETS: &[Preset] = &[
    Preset { kind: ProviderKind::Anthropic, ..preset("anthropic", "Anthropic", "", "claude-opus-5-6", "https://platform.claude.com/settings/keys") },
    preset("openai", "OpenAI", "https://api.openai.com/v1", "gpt-6.3-astra", "https://platform.openai.com/api-keys"),
    preset("openrouter", "OpenRouter", "https://openrouter.ai/api/v1", "anthropic/claude-opus-5.6", "https://openrouter.ai/keys"),
    preset("deepseek", "DeepSeek", "https://api.deepseek.com", "", "https://platform.deepseek.com/api_keys"),
    preset("google", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "", "https://aistudio.google.com/apikey"),
    preset("xai", "xAI", "https://api.x.ai/v1", "", "https://console.x.ai"),
    Preset { local: true, ..preset("ollama", "Ollama (on this computer)", "http://127.0.0.1:11434/v1", "", "") },
    Preset { local: true, ..preset("lmstudio", "LM Studio (on this computer)", "http://127.0.0.1:1234/v1", "", "") },
    preset("custom", "Custom (OpenAI-compatible)", "", "", ""),
];

/// An answer from the provider that is not a success.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub text: String,
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.status, self.text)
    }
}
impl std::error::Error for ApiError {}

pub struct Provider {
    config: ProviderConfig,
    key: String,
}

impl Provider {
    pub fn new(config: &ProviderConfig, key: &str) -> Provider {
        Provider { config: config.clone(), key: key.into() }
    }

    fn base(&self) -> String {
        let own = self.config.base_url.as_deref().filter(|u| !u.is_empty());
        own.unwrap_or(if self.config.kind == ProviderKind::Anthropic { "https://api.anthropic.com" } else { "https://api.openai.com/v1" }).trim_end_matches('/').to_string()
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let r = crate::http().request(method, format!("{}{path}", self.base())).timeout(Duration::from_secs(15 * 60));
        if self.config.kind == ProviderKind::Anthropic {
            r.header("x-api-key", &self.key).header("anthropic-version", "2023-06-01")
        } else {
            r.bearer_auth(if self.key.is_empty() { "none" } else { &self.key })
        }
    }

    /// Sends a request, and tries twice more when the provider is busy or the connection failed before an answer.
    async fn send(&self, build: impl Fn() -> reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let mut attempt = 0;
        loop {
            let (error, again, wait) = match build().send().await {
                Ok(r) if r.status().is_success() => return Ok(r),
                Ok(r) => {
                    let status = r.status().as_u16();
                    let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<f64>().ok());
                    let body = r.text().await.unwrap_or_default();
                    let text = serde_json::from_str::<J>(&body).ok().and_then(|j| j["error"]["message"].as_str().or(j["message"].as_str()).map(str::to_owned)).unwrap_or(body);
                    (anyhow!(ApiError { status, text: cut(&text, 400) }), matches!(status, 408 | 409 | 429 | 500..), wait)
                }
                Err(e) => (anyhow!(e.without_url()), true, None),
            };
            if !again || attempt >= 2 {
                return Err(error);
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_secs_f64(wait.unwrap_or(0.5 * attempt as f64).clamp(0.1, 30.0))).await;
        }
    }

    pub async fn models(&self) -> Result<Vec<String>> {
        let path = if self.config.kind == ProviderKind::Anthropic { "/v1/models?limit=1000" } else { "/models" };
        let j: J = self.send(|| self.request(reqwest::Method::GET, path).timeout(Duration::from_secs(20))).await?.json().await?;
        let mut out: Vec<String> = j["data"].as_array().into_iter().flatten().filter_map(|m| Some(m["id"].as_str()?.trim_start_matches("models/").to_string())).collect();
        if self.config.kind == ProviderKind::Openai {
            out.sort();
        }
        Ok(out)
    }

    pub async fn run(&self, r: &Request<'_>) -> Result<Reply> {
        match self.config.kind {
            ProviderKind::Anthropic => self.anthropic(r).await,
            ProviderKind::Openai => self.openai(r).await,
        }
    }

    async fn anthropic(&self, req: &Request<'_>) -> Result<Reply> {
        static FALLBACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^claude-(opus-5|sonnet-5-[56]|fable-5)").unwrap());
        static NO_ADAPTIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"haiku-4|sonnet-4-5|opus-4-5").unwrap());
        let model = &self.config.model;
        let official = self.config.base_url.as_deref().unwrap_or("").is_empty();
        let adaptive = !NO_ADAPTIVE.is_match(model);
        let mut body = json!({
            "model": model,
            "max_tokens": if adaptive { 64_000 } else { 32_000 },
            "stream": true,
            "system": [{ "type": "text", "text": req.system, "cache_control": { "type": "ephemeral" } }],
            "cache_control": { "type": "ephemeral" },
            "messages": req.messages.iter().map(to_anthropic).collect::<Vec<_>>(),
            "tools": req.tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.schema, "eager_input_streaming": official })).collect::<Vec<_>>(),
        });
        if adaptive {
            body["thinking"] = json!({ "type": "adaptive" });
            body["output_config"] = json!({ "effort": self.config.effort.as_deref().unwrap_or("medium") });
        }
        // If a safety check declines a request, Anthropic retries it on another model instead of returning nothing.
        let fallback = official && FALLBACK.is_match(model);
        if fallback {
            body["fallbacks"] = "default".into();
        }
        let response = self.send(|| {
            let r = self.request(reqwest::Method::POST, "/v1/messages").json(&body);
            if fallback { r.header("anthropic-beta", "server-side-fallback-2026-07-01") } else { r }
        }).await?;
        let mut blocks: Vec<J> = vec![];
        let mut inputs: BTreeMap<usize, String> = BTreeMap::new();
        let (mut stop, mut usage) = (String::new(), Obj::new());
        let mut events = Events::new(response);
        while let Some(e) = events.next().await? {
            let i = e["index"].as_u64().unwrap_or(0) as usize;
            match e["type"].as_str().unwrap_or("") {
                "message_start" => usage = e["message"]["usage"].as_object().cloned().unwrap_or_default(),
                "content_block_start" => {
                    blocks.resize(blocks.len().max(i + 1), J::Null);
                    blocks[i] = e["content_block"].clone();
                }
                "content_block_delta" if i < blocks.len() => {
                    let d = &e["delta"];
                    let field = match d["type"].as_str().unwrap_or("") {
                        "text_delta" => "text",
                        "thinking_delta" => "thinking",
                        "signature_delta" => "signature",
                        "input_json_delta" => {
                            inputs.entry(i).or_default().push_str(d["partial_json"].as_str().unwrap_or(""));
                            continue;
                        }
                        "citations_delta" => {
                            if let Some(c) = blocks[i].as_object_mut().map(|b| b.entry("citations").or_insert(json!([]))) {
                                if !c.is_array() {
                                    *c = json!([]);
                                }
                                c.as_array_mut().unwrap().push(d["citation"].clone());
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    let piece = d[field].as_str().unwrap_or("");
                    if field == "text" {
                        (req.on_text)(piece);
                    }
                    append(&mut blocks[i], field, piece);
                }
                "message_delta" => {
                    if let Some(s) = e["delta"]["stop_reason"].as_str() {
                        stop = s.into();
                    }
                    usage.extend(e["usage"].as_object().cloned().unwrap_or_default().into_iter().filter(|(_, v)| !v.is_null()));
                }
                "error" => return Err(anyhow!(ApiError { status: 500, text: cut(e["error"]["message"].as_str().unwrap_or("The model stopped with an error"), 400) })),
                _ => {}
            }
        }
        if stop.is_empty() {
            return Err(anyhow!("The connection to the AI provider dropped before the answer was complete."));
        }
        let mut calls = vec![];
        for (i, b) in blocks.iter_mut().enumerate().filter(|(_, b)| b["type"] == "tool_use") {
            let text = inputs.remove(&i).unwrap_or_default();
            let (args, invalid) = arguments(&text);
            b["input"] = args.clone();
            calls.push(ToolCall { id: text_at(b, "id"), name: text_at(b, "name"), args, invalid });
        }
        let stop = match stop.as_str() {
            "tool_use" => Stop::Tools,
            "max_tokens" => Stop::Length,
            "refusal" => Stop::Refusal,
            _ => Stop::End,
        };
        let n = |k: &str| usage.get(k).and_then(J::as_u64).unwrap_or(0);
        let cached = n("cache_read_input_tokens");
        Ok(Reply {
            text: blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect(),
            calls: if stop == Stop::Tools { calls } else { vec![] },
            raw: Raw { kind: ProviderKind::Anthropic, base_url: None, value: J::Array(blocks) },
            usage: Usage { input: n("input_tokens") + cached + n("cache_creation_input_tokens"), output: n("output_tokens"), cached },
            stop,
        })
    }

    async fn openai(&self, req: &Request<'_>) -> Result<Reply> {
        let mut messages = vec![json!({ "role": "system", "content": req.system })];
        req.messages.iter().for_each(|m| self.to_openai(m, &mut messages));
        let mut body = json!({ "model": self.config.model, "messages": messages, "stream": true, "stream_options": { "include_usage": true } });
        if !req.tools.is_empty() {
            body["tools"] = req.tools.iter().map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } })).collect();
        }
        if let Some(e) = &self.config.effort {
            body["reasoning_effort"] = e.as_str().into();
        }
        // Claude only reuses the unchanged start of a conversation when asked to. Other models do it by themselves.
        if self.base().contains("openrouter.ai") && self.config.model.starts_with("anthropic/") {
            body["cache_control"] = json!({ "type": "ephemeral" });
        }
        let response = self.send(|| self.request(reqwest::Method::POST, "/chat/completions").json(&body)).await?;
        let (mut text, mut finish, mut reasoning) = (String::new(), String::new(), String::new());
        let mut usage = Usage::default();
        let mut calls: BTreeMap<u64, (String, String, String)> = BTreeMap::new();
        let mut details: Vec<J> = vec![];
        let mut events = Events::new(response);
        while let Some(e) = events.next().await? {
            if let Some(why) = e["error"]["message"].as_str() {
                return Err(anyhow!(ApiError { status: e["error"]["code"].as_u64().unwrap_or(500) as u16, text: cut(why, 400) }));
            }
            if let Some(u) = e["usage"].as_object() {
                let n = |k: &str| u.get(k).and_then(J::as_u64).unwrap_or(0);
                usage = Usage { input: n("prompt_tokens"), output: n("completion_tokens"), cached: e["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0) };
            }
            let choice = &e["choices"][0];
            let delta = &choice["delta"];
            if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                text.push_str(t);
                (req.on_text)(t);
            }
            reasoning.push_str(delta["reasoning_content"].as_str().unwrap_or(""));
            for d in delta["reasoning_details"].as_array().into_iter().flatten() {
                // Pieces of one block share an index and arrive as fragments of text.
                match details.iter_mut().find(|x| x["index"] == d["index"] && x["type"] == d["type"]) {
                    Some(same) => {
                        for k in ["text", "summary", "data"] {
                            if let Some(piece) = d[k].as_str() {
                                append(same, k, piece);
                            }
                        }
                        if d["signature"].is_string() {
                            same["signature"] = d["signature"].clone();
                        }
                    }
                    None => details.push(d.clone()),
                }
            }
            for (n, t) in delta["tool_calls"].as_array().into_iter().flatten().enumerate() {
                let c = calls.entry(t["index"].as_u64().unwrap_or(n as u64)).or_default();
                if let Some(id) = t["id"].as_str().filter(|v| !v.is_empty()) {
                    c.0 = id.into();
                }
                if let Some(name) = t["function"]["name"].as_str().filter(|v| !v.is_empty()) {
                    c.1 = name.into();
                }
                c.2.push_str(t["function"]["arguments"].as_str().unwrap_or(""));
            }
            if let Some(f) = choice["finish_reason"].as_str() {
                finish = f.into();
            }
        }
        if finish.is_empty() && calls.is_empty() && text.is_empty() {
            return Err(anyhow!("The AI provider sent an empty answer."));
        }
        let calls: Vec<ToolCall> = calls.into_values().enumerate().map(|(i, (id, name, json))| {
            let (args, invalid) = arguments(&json);
            ToolCall { id: if id.is_empty() { format!("call_{:x}_{i}", now()) } else { id }, name, args, invalid }
        }).collect();
        let mut raw = Obj::new();
        if !details.is_empty() {
            raw.insert("reasoning_details".into(), details.into());
        }
        if !reasoning.is_empty() {
            raw.insert("reasoning_content".into(), reasoning.into());
        }
        static THINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<think>.*?</think>\s*").unwrap());
        let stop = match finish.as_str() {
            "length" => Stop::Length,
            _ if !calls.is_empty() => Stop::Tools,
            "content_filter" => Stop::Refusal,
            _ => Stop::End,
        };
        Ok(Reply {
            // Some local servers put their thinking into the text itself.
            text: THINK.replace_all(&text, "").into_owned(),
            calls: if stop == Stop::Length { vec![] } else { calls },
            raw: Raw { kind: ProviderKind::Openai, base_url: self.config.base_url.clone(), value: raw.into() },
            usage,
            stop,
        })
    }

    fn to_openai(&self, m: &Message, out: &mut Vec<J>) {
        match m {
            Message::User { text } => out.push(json!({ "role": "user", "content": text })),
            Message::Tool { results, note } => {
                out.extend(results.iter().map(|r| json!({ "role": "tool", "tool_call_id": r.id, "content": if r.error { format!("Error: {}", r.text) } else { filled(&r.text) } })));
                out.extend(note.iter().map(|n| json!({ "role": "user", "content": n })));
            }
            Message::Assistant { text, calls, raw } => {
                let mut o = json!({ "role": "assistant", "content": if !text.is_empty() { J::from(text.as_str()) } else if calls.is_empty() { "(no reply)".into() } else { J::Null } });
                if !calls.is_empty() {
                    o["tool_calls"] = calls.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.invalid.clone().unwrap_or_else(|| c.args.to_string()) } })).collect();
                }
                if let Some(r) = raw.as_ref().filter(|r| r.kind == ProviderKind::Openai && r.base_url == self.config.base_url)
                    && let Some(extra) = r.value.as_object()
                {
                    o.as_object_mut().unwrap().extend(extra.clone());
                }
                out.push(o);
            }
        }
    }
}

fn to_anthropic(m: &Message) -> J {
    match m {
        Message::User { text } => json!({ "role": "user", "content": text }),
        Message::Tool { results, note } => {
            let mut content: Vec<J> = results.iter().map(|r| json!({ "type": "tool_result", "tool_use_id": r.id, "content": filled(&r.text), "is_error": r.error })).collect();
            content.extend(note.iter().map(|n| json!({ "type": "text", "text": n })));
            json!({ "role": "user", "content": content })
        }
        Message::Assistant { raw: Some(Raw { kind: ProviderKind::Anthropic, value, .. }), .. } => json!({ "role": "assistant", "content": value }),
        Message::Assistant { text, calls, .. } => {
            let mut content = vec![];
            if !text.is_empty() || calls.is_empty() {
                content.push(json!({ "type": "text", "text": if text.is_empty() { "(no reply)" } else { text } }));
            }
            content.extend(calls.iter().map(|c| json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": if c.args.is_object() { c.args.clone() } else { json!({}) } })));
            json!({ "role": "assistant", "content": content })
        }
    }
}

fn filled(s: &str) -> String {
    if s.is_empty() { "(empty)".into() } else { s.into() }
}

fn text_at(v: &J, k: &str) -> String {
    v[k].as_str().unwrap_or("").into()
}

fn append(v: &mut J, key: &str, piece: &str) {
    match &mut v[key] {
        J::String(s) => s.push_str(piece),
        other => *other = piece.into(),
    }
}

fn arguments(text: &str) -> (J, Option<String>) {
    match serde_json::from_str::<J>(if text.trim().is_empty() { "{}" } else { text }) {
        Ok(v) if v.is_object() => (v, None),
        _ => (json!({}), Some(text.into())),
    }
}

/// Reads a stream of server-sent events, one JSON object at a time.
struct Events {
    body: futures::stream::BoxStream<'static, reqwest::Result<Vec<u8>>>,
    buffer: Vec<u8>,
    done: bool,
}
impl Events {
    fn new(r: reqwest::Response) -> Self {
        Events { body: r.bytes_stream().map(|b| b.map(|b| b.to_vec())).boxed(), buffer: vec![], done: false }
    }

    async fn next(&mut self) -> Result<Option<J>> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                if let Some(v) = self.parse(&line) {
                    return Ok(Some(v));
                }
            }
            if self.done {
                return Ok(None);
            }
            match self.body.next().await {
                Some(chunk) => self.buffer.extend(chunk.map_err(|e| anyhow!("The connection to the AI provider dropped: {}", e.without_url()))?),
                None => {
                    self.done = true;
                    let rest = std::mem::take(&mut self.buffer);
                    return Ok(self.parse(&rest));
                }
            }
        }
    }

    fn parse(&mut self, line: &[u8]) -> Option<J> {
        let line = String::from_utf8_lossy(line);
        let data = line.trim().strip_prefix("data:")?.trim();
        if data == "[DONE]" {
            self.done = true;
            return None;
        }
        serde_json::from_str(data).ok()
    }
}

pub fn explain(e: &anyhow::Error) -> String {
    let text = cut(&format!("{e:#}"), 400);
    match e.downcast_ref::<ApiError>().map(|a| a.status) {
        Some(401 | 403) => format!("The AI provider rejected the key. Check it in Settings. ({text})"),
        Some(404) => format!("The AI provider does not know this model. Pick another in Settings. ({text})"),
        Some(429) => format!("The AI provider says you are over its rate or spending limit. ({text})"),
        _ if e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_connect() || e.is_request()) => format!("Could not reach the AI provider. If it runs on this computer, check that it is started. ({text})"),
        _ => text,
    }
}
