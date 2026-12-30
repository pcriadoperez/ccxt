//! Connections to MCP servers the user added, over stdio or HTTP.
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, ClientRequest, CustomRequest, Implementation};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, RoleClient, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVENTS: &str = "io.modelcontextprotocol/events";
/// Servers start with a short list of variables, never the whole environment, which may hold the user's other secrets.
const ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LANG", "TMPDIR", "TEMP", "APPDATA", "LOCALAPPDATA", "USERPROFILE", "SystemRoot", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE",
];

type Client = RunningService<RoleClient, ClientConfig>;

#[derive(Default)]
struct Connection {
    config: McpServerConfig,
    client: Option<Arc<Client>>,
    tools: Vec<J>,
    events: Vec<String>,
    status: McpStatus,
    error: Option<String>,
}

pub struct Mcp {
    all: Mutex<Vec<Connection>>,
    changed: Box<dyn Fn() + Send + Sync>,
    secrets: Box<dyn Fn(&str) -> BTreeMap<String, String> + Send + Sync>,
    /// Holds subscriptions back until the first connections have been tried.
    ready: tokio::sync::watch::Sender<bool>,
}

impl Mcp {
    pub fn new(changed: impl Fn() + Send + Sync + 'static, secrets: impl Fn(&str) -> BTreeMap<String, String> + Send + Sync + 'static) -> Arc<Mcp> {
        Arc::new(Mcp { all: Default::default(), changed: Box::new(changed), secrets: Box::new(secrets), ready: tokio::sync::watch::channel(false).0 })
    }

    pub async fn sync(&self, configs: &[McpServerConfig]) {
        let new: Vec<McpServerConfig> = {
            let mut all = self.all.lock().unwrap();
            // Dropping a client closes its connection and ends its process.
            all.retain(|c| configs.contains(&c.config));
            let new: Vec<_> = configs.iter().filter(|c| !all.iter().any(|x| x.config.id == c.id)).cloned().collect();
            all.extend(new.iter().map(|c| Connection { config: c.clone(), ..Default::default() }));
            new
        };
        (self.changed)();
        futures::future::join_all(new.into_iter().map(|c| async move {
            let result = tokio::time::timeout(Duration::from_secs(60), self.connect(&c)).await.unwrap_or_else(|_| Err(anyhow!("The server did not answer within 60 seconds")));
            if let Some(x) = self.all.lock().unwrap().iter_mut().find(|x| x.config == c) {
                match result {
                    Ok((client, tools, events)) => (x.client, x.tools, x.events, x.status, x.error) = (Some(client), tools, events, McpStatus::Ready, None),
                    Err(e) => (x.status, x.error) = (McpStatus::Error, Some(cut(&format!("{e:#}"), 300))),
                }
            }
            (self.changed)();
        })).await;
        self.ready.send_replace(true);
    }

    async fn connect(&self, c: &McpServerConfig) -> Result<(Arc<Client>, Vec<J>, Vec<String>)> {
        let secrets = (self.secrets)(&c.id);
        let extensions = [(EVENTS.to_string(), Default::default())].into_iter().collect();
        let mut capabilities = ClientCapabilities::default();
        capabilities.extensions = Some(extensions);
        let info = ClientConfig::new(capabilities, Implementation::new("ccxt-harness", env!("CARGO_PKG_VERSION")));
        let mode = ClientLifecycleMode::Auto { preferred_versions: vec![rmcp::model::ProtocolVersion::LATEST], legacy_version: None };
        let client = if let Some(url) = c.url.as_ref().filter(|u| !u.is_empty()) {
            let headers = secrets.iter().map(|(k, v)| Ok((http::HeaderName::try_from(k)?, http::HeaderValue::try_from(v)?))).collect::<Result<HashMap<_, _>>>().map_err(|_| anyhow!("A header name or value is not valid"))?;
            info.serve_with_lifecycle(StreamableHttpClientTransport::from_config(StreamableHttpClientTransportConfig::with_uri(url.as_str()).custom_headers(headers)), mode).await?
        } else {
            let command = c.command.as_deref().filter(|c| !c.is_empty()).ok_or_else(|| anyhow!("The server needs a command or an address"))?;
            let mut cmd = tokio::process::Command::new(command);
            cmd.args(&c.args).env_clear().envs(ENV.iter().filter_map(|k| Some((*k, std::env::var_os(k)?)))).envs(&secrets).kill_on_drop(true);
            // An app opened from the Dock gets a bare PATH, so add the places where people install tools.
            #[cfg(unix)]
            if !secrets.contains_key("PATH") {
                let home = std::env::var("HOME").unwrap_or_default();
                cmd.env("PATH", format!("{}:/opt/homebrew/bin:/usr/local/bin:{home}/.local/bin:{home}/.homebrew/bin:/usr/bin:/bin", std::env::var("PATH").unwrap_or_default()));
            }
            let (process, _) = TokioChildProcess::builder(cmd).stderr(std::process::Stdio::null()).spawn().map_err(|e| anyhow!("Could not start {command}: {e}"))?;
            info.serve_with_lifecycle(process, mode).await?
        };
        let tools = client.list_all_tools().await?.iter().filter_map(|t| serde_json::to_value(t).ok()).collect();
        let offers = client.peer_info().map(|i| json!(&*i)).is_some_and(|i| i["capabilities"]["extensions"].get(EVENTS).is_some());
        let client = Arc::new(client);
        let events = if offers {
            let list = request(&client, "events/list", json!({})).await?;
            list["events"].as_array().into_iter().flatten().filter_map(|e| Some(e["name"].as_str()?.to_string())).collect()
        } else {
            vec![]
        };
        Ok((client, tools, events))
    }

    fn with<T>(&self, name: &str, f: impl FnOnce(&Connection, &Arc<Client>) -> T) -> Result<T> {
        let all = self.all.lock().unwrap();
        let c = all.iter().find(|c| c.config.id == name || c.config.name.eq_ignore_ascii_case(name)).ok_or_else(|| {
            let names: Vec<&str> = all.iter().map(|c| c.config.name.as_str()).collect();
            anyhow!("No MCP server \"{name}\". Connected: {}", if names.is_empty() { "none".into() } else { names.join(", ") })
        })?;
        match &c.client {
            Some(client) if !client.is_closed() => Ok(f(c, client)),
            Some(_) => bail!("{} is not ready: the server closed the connection", c.config.name),
            None => bail!("{} is not ready: {}", c.config.name, c.error.clone().unwrap_or_else(|| c.status.to_string())),
        }
    }

    pub fn tools(&self, server: &str, query: &str) -> Result<Vec<J>> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        self.with(server, |c, _| c.tools.iter().filter(|t| {
            let text = format!("{} {}", t["name"], t["description"]).to_lowercase();
            words.is_empty() || words.iter().any(|w| text.contains(w))
        }).cloned().collect())
    }

    pub fn tool(&self, server: &str, name: &str) -> Result<J> {
        self.with(server, |c, _| c.tools.iter().find(|t| t["name"] == name).cloned())?.ok_or_else(|| anyhow!("{server} has no tool \"{name}\""))
    }

    pub async fn call(&self, server: &str, name: &str, args: Obj) -> Result<String> {
        let client = self.with(server, |_, c| c.clone())?;
        let params = CallToolRequestParams::new(name.to_string()).with_arguments(args);
        let r = tokio::time::timeout(Duration::from_secs(120), client.call_tool(params)).await.map_err(|_| anyhow!("{server} did not answer within 2 minutes"))??;
        let r = serde_json::to_value(r)?;
        let text = r["content"].as_array().into_iter().flatten().map(|c| c["text"].as_str().map(str::to_owned).unwrap_or_else(|| format!("[{}]", c["type"].as_str().unwrap_or("data")))).collect::<Vec<_>>().join("\n");
        if r["isError"] == true {
            bail!("{}", cut(&text, 2000));
        }
        Ok(text)
    }

    /// Follows one kind of event for as long as this future is awaited, by asking the server for news now and then.
    pub async fn subscribe(&self, server: &str, event: &str, args: Obj, on_event: impl Fn(&str) + Send + Sync) -> Result<()> {
        let _ = self.ready.subscribe().wait_for(|r| *r).await;
        let (name, known) = self.with(server, |c, _| (c.config.name.clone(), c.events.clone()))?;
        if known.is_empty() {
            bail!("{name} does not offer MCP events");
        }
        if !known.iter().any(|e| e == event) {
            bail!("{name} has no event \"{event}\". It offers: {}", known.join(", "));
        }
        let (mut cursor, mut failures) = (J::Null, 0u32);
        loop {
            let client = self.with(server, |_, c| c.clone())?;
            let mut wait = 5_000;
            match request(&client, "events/poll", json!({ "name": event, "arguments": args, "cursor": cursor })).await {
                Ok(r) => {
                    failures = 0;
                    cursor = r["cursor"].clone();
                    for e in r["events"].as_array().into_iter().flatten() {
                        on_event(&format!("{name} event {event}: {}", cut(&e["data"].to_string(), 2000)));
                    }
                    wait = if r["hasMore"] == true { 0 } else { r["nextPollMs"].as_u64().unwrap_or(5_000).max(1_000) };
                }
                Err(e) if failures >= 8 => return Err(e),
                Err(_) => {
                    failures += 1;
                    wait = (wait << failures).min(60_000);
                }
            }
            drop(client);
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
    }

    pub fn views(&self) -> Vec<McpView> {
        self.all.lock().unwrap().iter().map(|c| {
            let gone = c.client.as_ref().is_some_and(|c| c.is_closed());
            McpView {
                config: c.config.clone(),
                status: if gone { McpStatus::Error } else { c.status },
                error: if gone { Some("The server closed the connection".into()) } else { c.error.clone() },
                tools: c.tools.len(),
                events: c.events.clone(),
            }
        }).collect()
    }

    pub fn close(&self) {
        self.all.lock().unwrap().clear();
    }
}

async fn request(client: &Client, method: &str, params: J) -> Result<J> {
    let r = client.send_request(ClientRequest::CustomRequest(CustomRequest::new(method, Some(params)))).await?;
    Ok(serde_json::to_value(r)?)
}
