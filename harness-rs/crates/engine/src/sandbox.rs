use crate::markets::Candle;
use crate::types::Obj;
use anyhow::{Result, anyhow, bail};
use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Object, Runtime};
use serde::Deserialize;
use serde_json::{Value as J, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

pub const HELPERS: &str = include_str!("helpers.js");
const DRIVER: &str = include_str!("driver.js");

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TickOutput {
    pub orders: Vec<J>,
    pub cancel: Vec<J>,
    pub alerts: Vec<J>,
    pub metrics: Obj,
    pub log: Vec<String>,
    pub state: J,
}

/// AI-written code runs in QuickJS. It has no network, files, timers or access to the app: it receives data and returns
/// what it wants, which then goes through the risk gate. Memory, stack and time are capped.
pub struct Vm {
    context: Context,
    runtime: Runtime,
    deadline: Arc<AtomicI64>,
    budget: i64,
    file: &'static str,
}

fn millis() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as i64
}

impl Vm {
    pub fn new(budget: i64, file: &'static str) -> Result<Vm> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(96 << 20);
        runtime.set_max_stack_size(512 << 10);
        let deadline = Arc::new(AtomicI64::new(0));
        let d = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || millis() > d.load(Relaxed))));
        let context = Context::full(&runtime)?;
        Ok(Vm { context, runtime, deadline, budget, file })
    }

    fn explain(&self, e: CaughtError, budget: i64) -> anyhow::Error {
        if millis() > self.deadline.load(Relaxed) {
            return anyhow!("Ran longer than {budget} ms and was stopped");
        }
        let CaughtError::Exception(x) = e else { return anyhow!("{e}") };
        let name = x.as_object().get::<_, String>("name").unwrap_or_else(|_| "Error".into());
        let stack = x.stack().unwrap_or_default();
        let line = stack.split_once(&format!("{}:", self.file)).map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>()).filter(|l| !l.is_empty());
        anyhow!("{name}: {}{}", x.message().unwrap_or_default(), line.map(|l| format!(" (line {l})")).unwrap_or_default())
    }

    fn within<T>(&self, budget: i64, work: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>) -> Result<T> {
        self.deadline.store(millis() + budget, Relaxed);
        self.context.with(|ctx| work(&ctx).catch(&ctx).map_err(|e| self.explain(e, budget)))
    }

    pub fn eval(&self, code: &str, name: &str) -> Result<()> {
        self.within(2000, |ctx| {
            let mut o = EvalOptions::default();
            (o.global, o.strict, o.filename) = (true, false, Some(name.into()));
            ctx.eval_with_options::<rquickjs::Value, _>(code, o).map(|_| ())
        })
    }

    pub fn call(&self, method: &str, arg: &str, budget: Option<i64>) -> Result<String> {
        self.within(budget.unwrap_or(self.budget), |ctx| {
            let host: Object = ctx.globals().get("__host")?;
            let f: Function = host.get(method)?;
            f.call::<_, rquickjs::Coerced<String>>((arg,)).map(|s| s.0)
        })
    }

    pub fn memory(&self) -> i64 {
        self.runtime.memory_usage().memory_used_size
    }
}

pub struct Sandbox(Vm);

impl Sandbox {
    pub fn new(code: &str) -> Result<Sandbox> {
        Self::with_budget(code, 400)
    }

    pub fn with_budget(code: &str, budget: i64) -> Result<Sandbox> {
        let vm = Vm::new(budget, "strategy.js")?;
        // Separate scripts, so strategy code can reuse a helper's name and error lines match its own source.
        vm.eval(HELPERS, "helpers.js")?;
        vm.eval(code, "strategy.js")?;
        vm.eval(DRIVER, "driver.js")?;
        if vm.call("ok", "", None)? != "true" {
            bail!("The code must define function onTick(ctx) {{ ... }}");
        }
        Ok(Sandbox(vm))
    }

    pub fn set_state(&self, state: &J) -> Result<()> {
        self.0.call("setState", &if state.is_null() { "{}".into() } else { state.to_string() }, None).map(|_| ())
    }

    pub fn tick(&self, ctx: &J) -> Result<TickOutput> {
        Ok(serde_json::from_str(&self.0.call("tick", &ctx.to_string(), None)?)?)
    }

    /// Backtests load each series once and then only pass an index, which is what makes them fast.
    pub fn load(&self, series: &[(&str, usize, &[Candle])]) -> Result<()> {
        let all: Obj = series.iter().map(|(id, limit, rows)| (id.to_string(), json!({ "limit": limit, "rows": rows }))).collect();
        self.0.call("load", &J::Object(all).to_string(), Some(10_000)).map(|_| ())
    }

    pub fn replay(&self, ctx: &J) -> Result<TickOutput> {
        Ok(serde_json::from_str(&self.0.call("replay", &ctx.to_string(), None)?)?)
    }
}

/// Runs heavy synchronous work without holding up the engine's other tasks.
pub fn heavy<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}
