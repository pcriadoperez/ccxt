(() => {
const sma = (a, n) => { if (a.length < n) return null; let s = 0; for (let i = a.length - n; i < a.length; i++) s += a[i]; return s / n; };
const ema = (a, n) => { if (a.length < n) return null; const k = 2 / (n + 1); let e = 0; for (let i = 0; i < n; i++) e += a[i]; e /= n; for (let i = n; i < a.length; i++) e = a[i] * k + e * (1 - k); return e; };
const stdev = (a, n) => { const m = sma(a, n); if (m === null) return null; let s = 0; for (let i = a.length - n; i < a.length; i++) s += (a[i] - m) ** 2; return Math.sqrt(s / n); };
const highest = (a, n) => a.length < n ? null : Math.max(...a.slice(-n));
const lowest = (a, n) => a.length < n ? null : Math.min(...a.slice(-n));
const rsi = (a, n = 14) => { if (a.length <= n) return null; let g = 0, l = 0; for (let i = 1; i <= n; i++) { const d = a[i] - a[i - 1]; if (d > 0) g += d; else l -= d; } g /= n; l /= n; for (let i = n + 1; i < a.length; i++) { const d = a[i] - a[i - 1]; g = (g * (n - 1) + Math.max(d, 0)) / n; l = (l * (n - 1) + Math.max(-d, 0)) / n; } return l === 0 ? 100 : 100 - 100 / (1 + g / l); };
const atr = (c, n = 14) => { if (c.length <= n) return null; let s = 0; for (let i = c.length - n; i < c.length; i++) s += Math.max(c[i].high - c[i].low, Math.abs(c[i].high - c[i - 1].close), Math.abs(c[i].low - c[i - 1].close)); return s / n; };
const bollinger = (a, n = 20, k = 2) => { const m = sma(a, n); if (m === null) return null; const d = stdev(a, n) * k; return { middle: m, upper: m + d, lower: m - d }; };
const closes = (c) => c.map((x) => x.close);
const fillPrice = (levels, amount) => { let left = amount, cost = 0; for (const [p, s] of levels) { const t = Math.min(left, s); cost += t * p; left -= t; if (left <= 1e-12) return cost / amount; } return null; };
Object.assign(globalThis, { sma, ema, stdev, highest, lowest, rsi, atr, bollinger, closes, fillPrice });
})()
