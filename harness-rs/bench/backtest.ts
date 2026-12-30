import { runBacktest } from '../src/engine/strategies' // run from harness/test;
const n = 20000, H = 3600_000, t0 = Date.now() - n * H;
let p = 100, s = 7; const rnd = () => (s = (s * 16807) % 2147483647) / 2147483647;
const rows: any[] = Array.from({ length: n }, (_, i) => { const o = p; p *= 1 + (rnd() - 0.5) * 0.01; return [Math.floor(t0 / H) * H + i * H, o, Math.max(o, p) * 1.001, Math.min(o, p) * 0.999, p, 10]; });
const code = `function sma(c, n) { let s = 0; for (let i = c.length - n; i < c.length; i++) s += c[i].close; return s / n; }
function onTick(ctx) { const c = ctx.data.c; if (c.length < 50) return; const f = sma(c, 10), g = sma(c, 50), held = ctx.accounts.P.balances.A?.free ?? 0;
  if (f > g && !held) return { orders: [{ account: 'P', symbol: 'A/USDT', side: 'buy', type: 'market', amount: 10 }] };
  if (f < g && held) return { orders: [{ account: 'P', symbol: 'A/USDT', side: 'sell', type: 'market', amount: held }] }; }`;
for (let k = 0; k < 3; k++) {
  const t = performance.now();
  const r = await runBacktest({ code, inputs: [{ id: 'c', kind: 'candles', exchange: 'okx', symbol: 'A/USDT', timeframe: '1h' }] as any, driver: 'c', series: new Map([['c', rows]]), params: {}, timeframe: '1h', stepMs: () => H, fees: new Map(), slippageBps: 0, accounts: [{ name: 'P', exchange: 'okx' }] });
  console.log((performance.now() - t).toFixed(0), 'ms', JSON.stringify(r.full));
}
