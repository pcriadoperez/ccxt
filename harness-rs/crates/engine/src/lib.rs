//! The trading engine: markets, orders, strategies, watches and the AI. It knows nothing about windows.
pub mod agent;
pub mod brokers;
pub mod compare;
pub mod engine;
pub mod host;
pub mod ids;
pub mod markets;
pub mod mcp;
pub mod news;
pub mod orders;
pub mod panels;
pub mod sandbox;
pub mod scan;
pub mod store;
pub mod strategies;
pub mod types;
pub mod vault;
pub mod venue;
pub mod watches;

/// One HTTP client for everything that is not an exchange, so connections are reused.
pub fn http() -> reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).build().expect("an HTTP client"));
    CLIENT.clone()
}

/// Starts the engine on threads of its own. Exchange code nests deeply, so the threads get large stacks.
pub fn start(dir: &std::path::Path, vault: vault::Vault) -> anyhow::Result<(tokio::runtime::Runtime, std::sync::Arc<engine::Engine>, tokio::sync::mpsc::UnboundedReceiver<engine::Event>)> {
    let store = std::sync::Arc::new(store::Store::new(dir)?);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(3).thread_stack_size(64 << 20).thread_name("engine").enable_all().build()?;
    let (engine, events) = runtime.block_on(async { engine::Engine::open(store, vault, markets::Markets::new()) });
    Ok((runtime, engine, events))
}
