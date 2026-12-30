// A small but real backtest: made-up prices, real arithmetic. 40 tries on the first 70%, one final test on the rest.
import { $, still, rng, stage, whenSeen, wait } from './market.js';

const N = 900, CUT = Math.floor(N * 0.7), TRIES = 40, FEE = 0.0006;
const out = $('#lab-log'), go = $('#lab-go'), fresh = $('#lab-new');
const SEEDS = [24, 17, 22, 3, 2, 18];
let turn = 0, seed = SEEDS[0], price = [], tries = [], best = null, veil = 1, running = 0, shown = 0;

function market (s) {
    const r = rng(s), p = [100]; let drift = 0, level = 100;
    for (let i = 1; i < N; i++) {
        if (i % 75 === 0) drift = (r() - 0.43) * 0.0034;
        level *= 1 + drift; const v = p[i - 1];
        p.push(v * (1 + drift + (level - v) / v * 0.05 + (r() + r() + r() - 1.5) * 0.011));
    }
    return p;
}
const mean = (a, i, n) => { let s = 0; for (let k = i - n + 1; k <= i; k++) s += a[k]; return s / n; };
function test (p, t) {
    const eq = [1]; let long = 0;
    for (let i = 1; i < N; i++) {
        let want = long;
        if (i - 1 >= t.slow) {
            if (t.kind === 'trend') want = mean(p, i - 1, t.fast) > mean(p, i - 1, t.slow) ? 1 : 0;
            else { const m = mean(p, i - 1, t.slow), d = p[i - 1] / m - 1; if (d < -t.band) want = 1; else if (d > 0) want = 0; }
        }
        const cost = want !== long ? FEE : 0; long = want;
        eq.push(eq[i - 1] * (1 + long * (p[i] / p[i - 1] - 1) - cost));
    }
    return eq;
}
const pct = (v) => `${v >= 0 ? '+' : '−'}${Math.abs(v * 100).toFixed(1)}%`;

const S = stage($('#lab-chart'), (g, W, H) => {
    if (!price.length) return;
    const all = [price.map((p) => p / price[0]), ...tries.map((t) => t.eq)];
    let lo = 1, hi = 1; for (const a of all) for (let i = 0; i < N; i += 6) { lo = Math.min(lo, a[i]); hi = Math.max(hi, a[i]); }
    const x = (i) => (i / (N - 1)) * W, y = (v) => 40 + (H - 64) * (1 - (Math.log(v) - Math.log(lo)) / (Math.log(hi) - Math.log(lo)));
    const line = (a, to, from = 0) => { g.beginPath(); for (let i = from; i <= to; i += 2) (i === from ? g.moveTo(x(i), y(a[i])) : g.lineTo(x(i), y(a[i]))); g.stroke(); };
    g.fillStyle = 'rgba(0,0,0,.2)'; g.fillRect(x(CUT), 0, W - x(CUT), H);
    g.strokeStyle = 'rgba(255,255,255,.35)'; g.lineWidth = 1; g.beginPath(); g.moveTo(0, y(1)); g.lineTo(W, y(1)); g.stroke();
    g.lineWidth = 1.2; g.strokeStyle = 'rgba(255,255,255,.38)'; tries.slice(0, shown).forEach((t) => { if (t !== best) line(t.eq, CUT); });
    g.setLineDash([2, 5]); g.strokeStyle = '#fff'; g.lineWidth = 1.5; line(all[0], veil < 1 ? N - 1 : CUT); g.setLineDash([]);
    if (best) {
        g.strokeStyle = '#ffd23c'; g.lineWidth = 3.5; g.lineJoin = 'round'; const to = CUT + Math.floor((N - 1 - CUT) * (1 - veil)); line(best.eq, to);
        g.fillStyle = '#ffd23c'; g.beginPath(); g.arc(x(to), y(best.eq[to]), 6, 0, 7); g.fill();
    }
    g.font = '500 14px "Funnel Sans", sans-serif'; g.textBaseline = 'top'; g.fillStyle = '#fff'; g.textAlign = 'left';
    g.fillText('It learns here', 14, 12); g.fillText(W < 560 ? 'Held back' : 'Held back for one final test', x(CUT) + 12, 12);
}, { loop: false });

const words = (t) => (t.kind === 'trend' ? `hold while the ${t.fast}-candle average is above the ${t.slow}` : `buy when price is ${(t.band * 100).toFixed(1)}% under its ${t.slow}-candle average`);
async function run () {
    const me = ++running; go.disabled = true; go.textContent = 'Running'; best = null; veil = 1; shown = 0;
    const r = rng(seed * 97 + 3);
    tries = Array.from({ length: TRIES }, (_, i) => {
        const t = i % 2 ? { kind: 'dip', slow: 10 + Math.floor(r() * 60), band: 0.006 + r() * 0.018 } : { kind: 'trend', fast: 3 + Math.floor(r() * 18), slow: 24 + Math.floor(r() * 80) };
        t.eq = test(price, t); t.seen = t.eq[CUT] - 1; t.real = t.eq[N - 1] / t.eq[CUT] - 1; return t;
    });
    for (let i = 0; i < TRIES; i++) {
        if (me !== running) return;
        shown = i + 1; const t = tries[i], win = !best || t.seen > best.seen; if (win) best = t;
        $('#lab-n').textContent = i + 1; $('#lab-seen').textContent = pct(best.seen); $('#lab-real').textContent = 'hidden';
        if (win || i % 4 === 0) out.textContent = `Try ${i + 1}: ${words(t)}. ${win ? 'Best so far.' : t.seen < 0 ? 'Loses after fees.' : 'Makes money, but less.'}`;
        S.paint(); await wait(win ? 170 : 60);
    }
    out.textContent = 'Forty tries done. Now the part it has never seen.'; await wait(900);
    if (!still) for (const t0 = performance.now(); veil > 0;) { if (me !== running) return; veil = Math.max(0, 1 - (performance.now() - t0) / 1500); S.paint(); await new Promise(requestAnimationFrame); }
    veil = 0; S.paint();
    const hold = price[N - 1] / price[CUT] - 1; $('#lab-real').textContent = pct(best.real);
    out.textContent = best.real <= 0 ? `It broke on unseen prices. Better to learn that here than with money. Back to the bench.`
        : best.real < hold ? `It made money, but just holding made ${pct(hold)}. Not worth the risk yet.`
            : `It held up where just holding made ${pct(hold)}. Less than before, as usual. Next stop: paper money.`;
    go.disabled = false; go.textContent = 'Run it again';
}
const load = () => { price = market(seed); tries = []; best = null; veil = 1; S.paint(); };
go.addEventListener('click', run);
fresh.addEventListener('click', () => { turn++; seed = SEEDS[turn] ?? 30 + turn; load(); run(); });
load(); whenSeen($('#lab-chart'), run, 0.4);
