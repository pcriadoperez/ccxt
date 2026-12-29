use super::prompt::{COMPACT, SYSTEM};
use super::providers::{Message, Provider, Request, Stop, ToolCall, ToolResult, explain};
use super::tools::{self, Context};
use crate::engine::Engine;
use crate::host::{Host, Part};
use crate::store::uid;
use crate::types::*;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use tokio_util::sync::CancellationToken;

const MAX_STEPS: usize = 40;
const MAX_RESULT: usize = 40_000;

pub struct Turn {
    pub text: String,
    /// false when a watch, the clock or a strategy started it, so nobody may be there to read.
    pub attended: bool,
    pub external: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct History {
    messages: Vec<Message>,
    external: bool,
}

/// One conversation per desk. Desks run side by side; within a desk, turns run one at a time.
pub struct Agent {
    pub desk: String,
    queue: Mutex<Vec<Turn>>,
    history: tokio::sync::Mutex<History>,
    /// Outside text stays in the history, so once a desk has read any, every later turn counts as influenced by it.
    tainted: Arc<AtomicBool>,
    running: Mutex<Option<CancellationToken>>,
    blocked: AtomicUsize,
    engine: Weak<Engine>,
}

impl Agent {
    pub fn new(desk: &str, engine: &Arc<Engine>) -> Arc<Agent> {
        let history: History = engine.store.read(&format!("chats/{desk}.json")).unwrap_or_default();
        Arc::new(Agent {
            desk: desk.into(),
            queue: Default::default(),
            tainted: Arc::new(AtomicBool::new(history.external)),
            history: tokio::sync::Mutex::new(history),
            running: Default::default(),
            blocked: Default::default(),
            engine: Arc::downgrade(engine),
        })
    }

    pub fn busy(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    pub fn waiting(&self) -> bool {
        self.blocked.load(Relaxed) > 0
    }

    /// The approval card is up, so the sidebar can show that this desk needs the user.
    pub fn block(&self, more: bool) {
        if more { self.blocked.fetch_add(1, Relaxed) } else { self.blocked.fetch_sub(1, Relaxed) };
    }

    pub fn send(self: &Arc<Self>, turn: Turn) {
        self.queue.lock().unwrap().push(turn);
        let mut running = self.running.lock().unwrap();
        if running.is_none() {
            let token = CancellationToken::new();
            *running = Some(token.clone());
            tokio::spawn(self.clone().run(token));
        }
    }

    pub fn stop(&self) {
        self.queue.lock().unwrap().clear();
        if let Some(t) = &*self.running.lock().unwrap() {
            t.cancel();
        }
    }

    async fn run(self: Arc<Self>, mut token: CancellationToken) {
        while let Some(e) = self.engine.upgrade() {
            e.changed(Part::Desks);
            let turn = {
                // Both locks, so a message sent right now either joins this run or starts a new one.
                let mut running = self.running.lock().unwrap();
                let mut queue = self.queue.lock().unwrap();
                if queue.is_empty() {
                    *running = None;
                    e.changed(Part::Desks);
                    return;
                }
                if token.is_cancelled() {
                    token = CancellationToken::new();
                    *running = Some(token.clone());
                }
                queue.remove(0)
            };
            let mut history = self.history.lock().await;
            let result = tokio::select! {
                r = self.turn(&e, turn, &mut history, &token) => Some(r),
                _ = token.cancelled() => None,
            };
            match result {
                Some(Ok(())) => {}
                Some(Err(why)) => e.say(&self.desk, Role::Error, &explain(&why), None),
                None => {
                    close_open_calls(&mut history.messages);
                    e.say(&self.desk, Role::Event, "Stopped.", None);
                }
            }
            self.save(&e, &mut history);
        }
    }

    fn save(&self, e: &Engine, h: &mut History) {
        h.external = self.tainted.load(Relaxed);
        e.store.write(&format!("chats/{}.json", self.desk), h);
    }

    async fn turn(&self, e: &Arc<Engine>, turn: Turn, h: &mut History, token: &CancellationToken) -> Result<()> {
        let Some((config, key)) = e.provider() else {
            e.say(&self.desk, Role::Error, "No AI provider is set up yet. Open Settings and add one.", None);
            return Ok(());
        };
        let provider = Provider::new(&config, &key);
        if turn.external {
            self.tainted.store(true, Relaxed);
        }
        let mut text = String::new();
        if h.messages.is_empty()
            && let Some(notes) = e.store.read_text("notes.md").filter(|n| !n.trim().is_empty())
        {
            text = format!("<notes_about_the_user>\n{notes}\n</notes_about_the_user>\n\n");
        }
        text += &if turn.attended { turn.text } else { format!("<event>\n{}\n</event>", turn.text) };
        text += &format!("\n\n<desk_state>{}</desk_state>", e.desk_state(&self.desk));
        h.messages.push(Message::User { text });
        let ctx = Context { desk: self.desk.clone(), tainted: self.tainted.clone() };
        let mut too_long = false;
        for _ in 0..MAX_STEPS {
            let id = uid("msg");
            let reply = provider.run(&Request { system: SYSTEM, messages: &h.messages, tools: tools::defs(), on_text: &|d| e.stream(&self.desk, &id, d) }).await?;
            e.count(&self.desk, &reply.usage);
            if reply.stop == Stop::Length {
                if std::mem::replace(&mut too_long, true) {
                    bail!("The model ran out of room twice. Ask for something smaller, or pick a model with a larger output limit.");
                }
                h.messages.push(Message::User { text: "Your last reply was cut off by the output limit and was discarded. Do it in smaller steps.".into() });
                continue;
            }
            if !reply.text.trim().is_empty() {
                e.say(&self.desk, Role::Assistant, reply.text.trim(), Some(id));
            }
            if reply.stop == Stop::Refusal {
                e.say(&self.desk, Role::Error, "The model declined this request.", None);
                return Ok(());
            }
            h.messages.push(reply.message());
            if reply.calls.is_empty() {
                if reply.usage.input > config.context_limit.unwrap_or(120_000) {
                    self.compact(e, &provider, h).await?;
                }
                return Ok(());
            }
            let results = futures::future::join_all(reply.calls.iter().map(|c| self.call(e, c, &ctx, token))).await;
            // The user can steer while the AI works: their message joins at the next step.
            let waiting: Vec<Turn> = self.queue.lock().unwrap().extract_if(.., |t| t.attended).collect();
            let note = waiting.iter().map(|t| format!("The user added while you were working:\n{}", t.text)).collect::<Vec<_>>().join("\n\n");
            h.messages.push(Message::Tool { results, note: (!note.is_empty()).then_some(note) });
            self.save(e, h);
        }
        e.say(&self.desk, Role::Event, &format!("Paused after {MAX_STEPS} steps. Send a message to continue."), None);
        Ok(())
    }

    async fn call(&self, e: &Arc<Engine>, c: &ToolCall, ctx: &Context, token: &CancellationToken) -> ToolResult {
        let fail = |text: String| ToolResult { id: c.id.clone(), text, error: true };
        if let Some(bad) = &c.invalid {
            return fail(format!("The arguments were not valid JSON: {}", cut(bad, 300)));
        }
        let Some(label) = tools::label(&c.name, &c.args) else { return fail(format!("There is no tool called \"{}\".", c.name)) };
        let id = uid("tool");
        let show = |status: ToolStatus, detail: Option<&str>| {
            let card = ToolCard { name: c.name.clone(), label: cut(&label, 160), status, detail: detail.map(|d| cut(d, 4000)) };
            e.chat_item(&self.desk, ChatItem { id: id.clone(), time: now(), role: Role::Tool, text: String::new(), tool: Some(card) });
        };
        show(ToolStatus::Running, None);
        // Marks the card when the user presses stop and this future is dropped.
        let guard = Dropped(Some(|| show(ToolStatus::Error, Some("Stopped by the user"))));
        let result = tools::run(e.clone(), c.name.clone(), c.args.clone(), ctx.clone(), token.clone()).await;
        std::mem::forget(guard);
        match result {
            Ok(v) => {
                let text = e.redact(&if let J::String(s) = v { s } else { v.to_string() });
                show(ToolStatus::Ok, Some(&text));
                let n = text.chars().count();
                ToolResult { id: c.id.clone(), text: if n > MAX_RESULT { format!("{}\n[cut off: {n} characters in total, ask for less]", cut(&text, MAX_RESULT)) } else { text }, error: false }
            }
            Err(why) => {
                let text = cut(&e.redact(&format!("{why:#}")), 2000);
                show(ToolStatus::Error, Some(&text));
                fail(text)
            }
        }
    }

    /// Replace a long history with a summary. The new history starts clean, so nothing refers to removed turns.
    async fn compact(&self, e: &Arc<Engine>, provider: &Provider, h: &mut History) -> Result<()> {
        e.say(&self.desk, Role::Event, "Summarising the conversation to save room.", None);
        let mut messages = h.messages.clone();
        messages.push(Message::User { text: COMPACT.into() });
        let reply = provider.run(&Request { system: SYSTEM, messages: &messages, tools: tools::defs(), on_text: &|_| {} }).await?;
        if !reply.text.trim().is_empty() {
            h.messages = vec![
                Message::User { text: format!("<summary_of_earlier_conversation>\n{}\n</summary_of_earlier_conversation>", reply.text) },
                Message::Assistant { text: "Understood. I have the desk.".into(), calls: vec![], raw: None },
            ];
        }
        Ok(())
    }
}

struct Dropped<F: FnOnce()>(Option<F>);
impl<F: FnOnce()> Drop for Dropped<F> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

/// Providers refuse a history in which a tool call has no result, which is what stopping half way leaves behind.
fn close_open_calls(messages: &mut Vec<Message>) {
    if let Some(Message::Assistant { calls, .. }) = messages.last()
        && !calls.is_empty()
    {
        let results = calls.iter().map(|c| ToolResult { id: c.id.clone(), text: "Stopped by the user".into(), error: true }).collect();
        messages.push(Message::Tool { results, note: None });
    }
}
