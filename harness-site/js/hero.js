// The hero: one chart, two cursors. You draw, the scripted AI answers on the chart.
import { $, $$, YOU, AI, still, usd, wait, clamp, candles, drawCandles, stage } from './market.js';

const hero = $('#top'), canvas = $('#hero-chart'), text = $('#hero-text'), dock = $('#hero-dock');
const you = $('#cur-you'), ai = $('#cur-ai'), say = $('#ai-say'), field = $('#hero-input');
const WIDE = [[0, 0.2], [0.09, 0.3], [0.19, 0.1], [0.3, 0.25], [0.4, 0.14], [0.5, 0.33], [0.57, 0.27], [0.68, 0.64], [0.77, 0.56], [0.88, 0.92], [1, 0.82]];
const MID = [[0, 0.2], [0.1, 0.32], [0.2, 0.08], [0.32, 0.24], [0.42, 0.1], [0.55, 0.26], [0.64, 0.16], [0.74, 0.6], [0.82, 0.5], [0.92, 0.92], [1, 0.8]];
const TALL = [[0, 0.3], [0.12, 0.45], [0.25, 0.12], [0.4, 0.5], [0.52, 0.36], [0.68, 0.75], [0.8, 0.58], [0.92, 0.94], [1, 0.86]];
const BASE = 47200, SPAN = 1600;

let list = [], n = 0, box = null, drawings = [], plan = null, mark = null, goal = null, home = 0, bell = null;
let turn = 0, touched = false, drag = null, lastTick = 0;

const S = stage(canvas, draw);

function layout (W, H) {
    const wide = W >= 860, o = hero.getBoundingClientRect();
    const t = text.getBoundingClientRect(), d = dock.getBoundingClientRect();
    const top = wide ? 118 : t.bottom - o.top + 26, bottom = (wide ? H - 118 : d.top - o.top - 160) - 26;
    const right = W - (wide ? 86 : 62), room = wide ? 0.2 : 0.17;
    const cw = wide ? 15 : 9, count = Math.floor((right * (1 - room)) / cw);
    if (!box || count !== n || wide !== box.wide) {
        n = count; list = candles(wide ? (W < 1240 ? MID : WIDE) : TALL, n, { base: BASE, span: SPAN, seed: 21, noise: wide ? 0.034 : 0.05 });
        home = list[n - 1].c;
    }
    box = { wide, top, bottom, right, cw, W, H };
}
const X = (i) => (i + 0.5) * box.cw, Y = (p) => box.bottom - ((p - BASE) / SPAN) * (box.bottom - box.top) * 0.98;
const iAt = (x) => x / box.cw - 0.5, pAt = (y) => BASE + ((box.bottom - y) / ((box.bottom - box.top) * 0.98)) * SPAN;
const lineAt = (d, i) => (d.b.i === d.a.i ? d.a.p : d.a.p + ((d.b.p - d.a.p) * (i - d.a.i)) / (d.b.i - d.a.i));

function tick (t) {
    if (t - lastTick < 110) return;
    lastTick = t;
    const k = list[n - 1], aim = goal ? goal.price() : home;
    k.c += (aim - k.c) * (goal ? 0.09 : 0.03) + (Math.random() - 0.5) * (goal ? 10 : 22);
    k.h = Math.max(k.h, k.c); k.l = Math.min(k.l, k.c);
    // A long move becomes several candles, and the drawings move left with the rest.
    if (Math.abs(k.c - k.o) > 90) { list.shift(); list.push({ o: k.c, c: k.c, h: k.c, l: k.c, v: 0.3 + Math.random() * 0.7 }); for (const d of drawings) if (!d.live) { d.a.i--; d.b.i--; } }
    if (goal && Math.abs(k.c - aim) < 14) { const g = goal; goal = null; list[n - 1].c = aim; g.done(aim); }
}

function draw (g, W, H, t) {
    layout(W, H);
    if (!still) tick(t);
    const { right, wide, top, bottom, cw } = box, last = list[n - 1];
    g.font = '500 12px "IBM Plex Sans Condensed", sans-serif'; g.textBaseline = 'middle';
    const tags = [[usd(last.c), Y(last.c), '#0b0b0c']];
    // Grid and prices
    for (let p = BASE; p <= BASE + SPAN; p += wide ? 200 : 400) {
        const y = Math.round(Y(p)) + 0.5;
        const from = wide && y < text.getBoundingClientRect().bottom - hero.getBoundingClientRect().top + 10 ? text.offsetLeft + text.offsetWidth + 30 : 0;
        g.strokeStyle = '#e6e6ea'; g.lineWidth = 1; g.beginPath(); g.moveTo(from, y); g.lineTo(right, y); g.stroke();
        if ([last.c, ...(plan ? [plan.target, plan.stop] : [])].some((q) => Math.abs(Y(q) - y) < 17)) continue;
        g.fillStyle = '#6a6a73'; g.textAlign = 'left'; g.fillText(usd(p), right + 10, y);
    }
    // Volume
    g.fillStyle = '#ededf1';
    list.forEach((k, i) => { const h = k.v * (wide ? 46 : 22); g.fillRect(Math.round(X(i) - cw * 0.33), bottom + 18 - h, Math.round(cw * 0.66), h); });
    // The AI's plan sits under the candles
    if (plan) {
        const a = plan.t = Math.min(1, plan.t + (still ? 1 : 0.05)), x = X(n) + 4, w = (right - x) * a, long = plan.target > plan.entry;
        const ye = Y(plan.entry), yt = Y(plan.target), ys = Y(plan.stop);
        g.fillStyle = 'rgba(43,59,255,.13)'; g.fillRect(x, Math.min(ye, yt), w, Math.abs(ye - yt));
        g.save(); g.beginPath(); g.rect(x, Math.min(ye, ys), w, Math.abs(ye - ys)); g.clip();
        g.strokeStyle = 'rgba(43,59,255,.35)'; g.beginPath();
        for (let k = -80; k < w + 80; k += 7) { g.moveTo(x + k, Math.min(ye, ys)); g.lineTo(x + k + 60, Math.min(ye, ys) + 60); g.moveTo(x + k, Math.min(ye, ys) + 60); g.lineTo(x + k + 60, Math.min(ye, ys) + 120); }
        g.stroke(); g.restore();
        g.strokeStyle = AI; g.lineWidth = 2; g.beginPath();
        for (const y of [ye, yt, ys]) { g.moveTo(x, y); g.lineTo(x + w, y); }
        g.stroke();
        if (a > 0.7) tags.push([`${wide ? 'Target ' : ''}${usd(plan.target)}`, Y(plan.target), AI], [`${wide ? 'Stop ' : ''}${usd(plan.stop)}`, Y(plan.stop), AI]);
        plan.long = long;
    }
    drawCandles(g, list, { x: X, w: cw, y: Y, up: '#0b0b0c', down: '#0b0b0c', hollow: true, gap: 0.36 });
    // Current price
    const y = Y(last.c);
    g.setLineDash([2, 4]); g.strokeStyle = '#0b0b0c'; g.lineWidth = 1; g.beginPath(); g.moveTo(X(n - 1), y); g.lineTo(right, y); g.stroke(); g.setLineDash([]);
    // Price tags, pushed apart when they would overlap
    tags.sort((p, q) => p[1] - q[1]); for (let i = 1; i < tags.length; i++) tags[i][1] = Math.max(tags[i][1], tags[i - 1][1] + 21);
    for (const [s, ty, c] of tags) pill(g, s, right + 4, ty, c);
    // Drawings
    for (const d of drawings) {
        d.t = Math.min(1, d.t + (still || d.live ? 1 : 0.045));
        const c = d.by === 'ai' ? AI : YOU, xa = X(d.a.i), xb = X(d.b.i), e = 1 - (1 - d.t) ** 3;
        const px = xa + (xb - xa) * e, py = Y(d.a.p + (d.b.p - d.a.p) * e);
        g.strokeStyle = c; g.lineWidth = 3; g.lineCap = 'round'; g.beginPath(); g.moveTo(xa, Y(d.a.p)); g.lineTo(px, py); g.stroke();
        if (d.t === 1 && !d.live) { const r = Math.max(d.a.i, d.b.i); g.setLineDash([3, 8]); g.lineWidth = 2; g.beginPath(); g.moveTo(X(r), Y(lineAt(d, r))); g.lineTo(right, Y(lineAt(d, iAt(right)))); g.stroke(); g.setLineDash([]); }
        g.fillStyle = '#fff'; g.lineWidth = 2.5;
        for (const [hx, hy] of [[xa, Y(d.a.p)], [px, py]]) { g.beginPath(); g.arc(hx, hy, 4.5, 0, 7); g.fill(); g.stroke(); }
    }
    if (bell) { g.fillStyle = AI; g.beginPath(); g.arc(X(n) + 10, Y(bell), 5 + (still ? 0 : Math.sin(t / 200) * 2), 0, 7); g.fill(); }
    if (mark) {
        const mx = X(n - 1), s = mark.side === 'buy' ? 1 : -1, my = Y(mark.p) + 22 * s;
        g.fillStyle = AI; g.beginPath(); g.moveTo(mx, my - 12 * s); g.lineTo(mx - 9, my + 4 * s); g.lineTo(mx + 9, my + 4 * s); g.fill();
        g.font = '600 13px "Funnel Sans", sans-serif'; g.textAlign = 'center'; g.fillText(`${mark.side === 'buy' ? 'Bought' : 'Sold'} $25`, mx, my + 16 * s);
    }
}
function pill (g, s, x, y, c) {
    g.font = '600 12px "IBM Plex Sans Condensed", sans-serif';
    const w = Math.min(g.measureText(s).width + 12, 90);
    const left = Math.min(x, box.W - w - 2);
    g.fillStyle = c; g.beginPath(); g.roundRect(left, y - 10, w, 20, 3); g.fill();
    g.fillStyle = '#fff'; g.textAlign = 'left'; g.fillText(s, left + 6, y + 0.5);
}

// ---- cursors and speech
const put = (el, x, y) => { el.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`; el.dataset.x = x; el.dataset.y = y; };
function fly (el, x, y, ms = 620) {
    el.style.transition = still ? 'none' : `transform ${ms}ms cubic-bezier(.3,.9,.3,1), opacity .2s`;
    el.style.opacity = 1; put(el, x, y);
    return wait(ms);
}
function speak (html, actions = []) {
    say.replaceChildren();
    const p = document.createElement('p'); p.textContent = html; say.append(p);
    if (actions.length) {
        const row = document.createElement('div');
        for (const [name, fn, main] of actions) { const b = document.createElement('button'); b.type = 'button'; b.textContent = name; if (main) b.className = 'main'; b.onclick = () => { touched = true; fn(); }; row.append(b); }
        say.append(row);
    }
    say.hidden = false; place();
}
function place () {
    if (!box) return;
    if (!box.wide) { say.style.transform = ''; return; }
    const w = say.offsetWidth, h = say.offsetHeight, x = +ai.dataset.x, y = +ai.dataset.y, t = text.offsetLeft + text.offsetWidth, tb = text.offsetTop + text.offsetHeight;
    const low = plan ? Math.max(Y(plan.stop), Y(plan.target), Y(plan.entry)) : y + 40;
    let left = clamp(plan ? box.right - w : x - w - 16, 20, box.right - w), top = low + 18 + h < box.H - 16 ? low + 18 : plan ? Math.max(84, Math.min(Y(plan.stop), Y(plan.target)) - h - 18) : box.H - h - 24;
    if (left < t && top < tb + 14) top = Math.min(tb + 18, box.H - h - 24);
    say.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
}

function touches (d) {
    let c = 0, on = false;
    for (let i = Math.max(0, Math.ceil(Math.min(d.a.i, d.b.i))); i < n; i++) {
        const v = lineAt(d, i), near = list[i].l - SPAN * 0.02 <= v && list[i].h + SPAN * 0.02 >= v;
        if (near && !on) c++;
        on = near;
    }
    return c;
}

async function answer (d, ask = '') {
    const me = ++turn, last = list[n - 1].c, at = lineAt(d, n - 1), up = at <= last;
    plan = null; mark = null; goal = null; bell = null; say.hidden = true;
    const risk = SPAN * 0.075;
    const ex = Math.min(X(n) + 10, box.right - 20);
    await fly(ai, ex, clamp(Y(at), box.top, box.bottom));
    if (me !== turn) return;
    const t = touches(d), slope = d.b.i === d.a.i ? 0 : (d.b.p - d.a.p) / (d.b.i - d.a.i);
    const own = d.by === 'you';
    const where = !own ? (ask === 'plan' ? `Here is a plan: ${up ? 'buy' : 'sell'} at ${usd(at)}, stop at ${usd(at + (up ? -risk : risk))}, target ${usd(at + (up ? 2 : -2) * risk)}.` : ask === 'trend' ? `I joined the two big lows. The trend is at ${usd(at)} now.` : `I see ${up ? 'support' : 'resistance'} at ${usd(at)}.`) : Math.abs(slope) < 0.6 ? `Your level is at ${usd(at)}.` : `Your line is at ${usd(at)} now, ${slope > 0 ? 'rising' : 'falling'} $${usd(Math.abs(slope))} a candle.`;
    const hits = t > 1 ? `Price met it ${t} times.` : t === 1 ? 'Price met it once.' : 'Price has not met it yet.';
    if (at < BASE - 60 || at > BASE + SPAN + 60) { speak(`${where} That is off this chart, so I would only set an alert.`, [['Draw another', reset]]); return; }
    plan = { entry: at, stop: at + (up ? -risk : risk), target: at + (up ? 2 : -2) * risk, t: 0 };
    await fly(ai, ex + 14, clamp(Math.min(Y(plan.target), Y(plan.stop)) - 8, box.top - 30, box.bottom), 500);
    if (me !== turn) return;
    speak(ask === 'plan' ? `${where} You would risk 1 to make 2.` : `${where} ${hits} I marked a target, and a stop where the idea is wrong.`, [
        [up ? 'Buy if it touches' : 'Sell if it touches', () => trade(d, up), true],
        ['Alert me', () => { bell = at; speak(`Done. I will tell you when price reaches ${usd(at)}. Watching costs nothing until it does.`); }],
    ]);
    if (!box.wide) { ai.style.transition = 'opacity .6s .8s'; ai.style.opacity = 0; }
    if (!touched) $('#hint').classList.add('show');
}
function trade (d, up) {
    const me = ++turn; say.hidden = true;
    const at = lineAt(d, n - 1);
    speak(`Waiting for ${usd(at)}.`);
    const done = async (p) => {
        if (me !== turn) return;
        mark = { side: up ? 'buy' : 'sell', p }; home = p + (up ? 1 : -1) * SPAN * 0.05;
        await fly(ai, X(n - 1) + 26, Y(p) - 74, 400);
        if (me === turn) speak(`It touched. I ${up ? 'bought' : 'sold'} $25 on your paper account at ${usd(p)}. The stop and the target are in.`, [['Clear and draw again', reset]]);
    };
    if (still) { list[n - 1].c = at; done(at); S.paint(); } else goal = { price: () => at, done };
}
function reset () { turn++; drawings = []; plan = mark = goal = bell = null; home = BASE + SPAN * 0.8; speak('Your turn. Drag across the chart to draw a line.'); S.paint(); }

// ---- scripted requests from the box or the chips
const lows = (from, to) => { let m = from; for (let i = from; i < to; i++) if (list[i].l < list[m].l) m = i; return m; };
function ask (q) {
    touched = true; $('#hint').hidden = true; hideGhost(); const s = q.toLowerCase();
    const aiLine = (a, b) => { const d = { by: 'ai', a, b, t: 0 }; drawings = [d]; return d; };
    if (/\b(eth|ethereum|sol|solana|doge|xrp|stock|gold)/.test(s)) { turn++; return speak('This demo chart is Bitcoin only. In the app, ask for any market on any exchange you connect.'); }
    if (/clear|reset|again|undo/.test(s)) return reset();
    if (/support|floor|level|low/.test(s)) { const m = lows(Math.floor(n * 0.7), n - 4), p = list[m].l; return answer(aiLine({ i: m, p }, { i: n - 1, p })); }
    if (/resist|ceiling|top|high|short|sell/.test(s)) { let m = Math.floor(n * 0.6); for (let i = m; i < n - 1; i++) if (list[i].h > list[m].h) m = i; const p = list[m].h; return answer(aiLine({ i: m, p }, { i: n - 1, p })); }
    if (/trend|line|draw|channel/.test(s)) { const a = lows(Math.floor(n * 0.12), Math.floor(n * 0.35)), b = lows(Math.floor(n * 0.7), n - 4); return answer(aiLine({ i: a, p: list[a].l }, { i: b, p: list[b].l }), 'trend'); }
    if (/buy|long|plan|trade|stop|target|risk/.test(s)) { const d = drawings[drawings.length - 1]; if (d && d.by === 'you' && !plan) return answer(d); const m = lows(Math.floor(n * 0.7), n - 4), p = list[m].l; return answer(aiLine({ i: m, p }, { i: n - 1, p }), 'plan'); }
    if (/alert|tell|warn|wake/.test(s)) { bell = list[n - 1].c - 180; return speak(`Alert set at ${usd(bell)}. In the app it can reach your phone too.`); }
    turn++;
    speak('I am a scripted stand-in on this page, so I only know support, trend, plan and alert. The real one takes any sentence.');
}
$('#hero-form').addEventListener('submit', (e) => { e.preventDefault(); const q = field.value.trim(); if (q) { ask(q); field.value = ''; } });
$$('#hero-chips button').forEach((b) => b.addEventListener('click', () => ask(b.dataset.q)));

// ---- your cursor
let ghost = false;
function hideGhost () { if (ghost) { ghost = false; you.style.opacity = 0; if (drag) { drag = null; } } }
const local = (e) => { const r = hero.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
canvas.addEventListener('pointermove', (e) => {
    const [x, y] = local(e);
    if (e.pointerType === 'mouse') { ghost = false; you.style.transition = 'opacity .15s'; you.style.opacity = 1; put(you, x, y); }
    if (drag && drag.id === e.pointerId) { drag.d.b = { i: iAt(clamp(x, 0, box.right)), p: pAt(clamp(y, box.top - 40, box.bottom + 20)) }; if (still) S.paint(); }
});
canvas.addEventListener('pointerleave', (e) => { if (!drag && e.pointerType === 'mouse') you.style.opacity = 0; });
canvas.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    const [x, y] = local(e);
    if (y < box.top - 60 || y > box.bottom + 40 || x > box.right) return;
    touched = true; $('#hint').hidden = true; hideGhost(); turn++; goal = null;
    const p = { i: iAt(x), p: pAt(y) }, d = { by: 'you', a: p, b: { ...p }, t: 1, live: true };
    drag = { id: e.pointerId, d, x, old: drawings }; drawings = [d]; plan = mark = bell = null; say.hidden = true;
    canvas.setPointerCapture(e.pointerId);
    if (e.pointerType !== 'mouse') { you.style.transition = 'opacity .15s'; you.style.opacity = 0; }
});
const end = (e) => {
    if (!drag || drag.id !== e.pointerId) return;
    const { d, old } = drag; drag = null; d.live = false;
    if (e.type === 'pointercancel') { drawings = old; return; }
    if (Math.abs(X(d.b.i) - X(d.a.i)) < 34) { drawings = []; reset(); return; }
    if (d.b.i < d.a.i) [d.a, d.b] = [d.b, d.a];
    if (Math.abs(Y(d.a.p) - Y(d.b.p)) < 9) d.b.p = d.a.p;
    answer(d);
};
canvas.addEventListener('pointerup', end); canvas.addEventListener('pointercancel', end);
addEventListener('resize', () => { if (say.hidden || !box) return; requestAnimationFrame(place); });

// ---- opening move: a ghost of you draws the first line
(async () => {
    await document.fonts?.ready; await wait(700);
    if (touched || !box) return;
    const a = lows(Math.floor(n * 0.12), Math.floor(n * 0.3)), b = lows(Math.floor(n * 0.7), Math.floor(n * 0.86));
    const from = { i: a, p: list[a].l - 14 }, to = { i: b, p: list[b].l - 14 };
    ghost = true;
    if (!still) {
        put(you, X(from.i) - 60, Y(from.p) + 90); await fly(you, X(from.i), Y(from.p), 600);
        if (touched) return;
        const d = { by: 'you', a: from, b: { ...from }, t: 1, live: true }; drawings = [d];
        const t0 = performance.now(), ms = 1150;
        you.style.transition = 'opacity .2s';
        await new Promise((done) => {
            const step = (t) => {
                if (touched || !ghost && drag) return done();
                const k = clamp((t - t0) / ms, 0, 1), e = k * k * (3 - 2 * k);
                d.b = { i: from.i + (to.i - from.i) * e, p: from.p + (to.p - from.p) * e };
                if (ghost) put(you, X(d.b.i), Y(d.b.p));
                if (k < 1) requestAnimationFrame(step); else done();
            };
            requestAnimationFrame(step);
        });
        if (touched) return;
        d.live = false; answer(d); await wait(2200); if (ghost) you.style.opacity = 0;
    } else { const d = { by: 'you', a: from, b: to, t: 1 }; drawings = [d]; answer(d); S.paint(); }
})();
