;(() => {
  const tick = typeof onTick === 'function' ? onTick : undefined;
  const parse = JSON.parse, text = JSON.stringify;
  let series = {}, state = {}, logs = [];
  const candle = (r) => ({ time: r[0], open: r[1], high: r[2], low: r[3], close: r[4], volume: r[5] });
  const run = (ctx) => {
    logs = [];
    ctx.state = state;
    ctx.log = (...a) => { if (logs.length < 20) logs.push(a.map((x) => typeof x === 'string' ? x : text(x)).join(' ').slice(0, 300)); };
    const out = tick(ctx) || {};
    state = out.state !== undefined ? out.state : ctx.state;
    return text({ orders: out.orders || [], cancel: out.cancel || [], alerts: out.alerts || [], metrics: out.metrics || {}, log: logs, state });
  };
  globalThis.__host = Object.freeze({
    ok: () => !!tick,
    setState: (s) => { state = parse(s); },
    tick: (s) => { const ctx = parse(s); for (const k in ctx.data) if (Array.isArray(ctx.data[k])) ctx.data[k] = ctx.data[k].map(candle); return run(ctx); },
    load: (s) => { const raw = parse(s); for (const k in raw) series[k] = { limit: raw[k].limit, rows: raw[k].rows.map(candle) }; },
    replay: (s) => {
      const ctx = parse(s);
      for (const k in ctx.upto) { const end = ctx.upto[k]; ctx.data[k] = series[k].rows.slice(Math.max(0, end - series[k].limit), end); }
      delete ctx.upto;
      return run(ctx);
    },
  });
})();
