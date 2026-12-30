// "Ask for a desk": one window that rebuilds itself for each sentence.
import { $, still, usd, candles, drawCandles, stage, whenSeen, wait } from './market.js';

const win = $('#win'), section = $('#desks'), board = $('#win-board'), chat = $('#win-chat'), menu = $('#asks');
const path = [[0, 0.62], [0.1, 0.8], [0.2, 0.55], [0.32, 0.7], [0.42, 0.3], [0.55, 0.44], [0.66, 0.12], [0.8, 0.4], [0.9, 0.3], [1, 0.58]];
const series = candles(path, 64, { seed: 11, noise: 0.05 });

const table = (head, rows) => `<table><thead><tr>${head.map((h) => `<th>${h}</th>`).join('')}</tr></thead><tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join('')}</tr>`).join('')}</tbody></table>`;
const up = (s) => `<b class="up">${s}</b>`, down = (s) => `<b class="down">${s}</b>`;
const bars = (rows) => rows.map(([n, v, s]) => `<div class="odds"><span>${n}</span><b>${s ?? v + '%'}</b><i style="width:${v}%"></i></div>`).join('');

// Boxes are [left, top, width, height] in percent: wide window, then phone.
const DESKS = [
    { id: 'arb', ask: 'Build me an arbitrage desk for the big coins', reply: 'Done. It compares four exchanges and trades on paper only when the gap beats both fees.', ground: '#ffffff', chart: 'candles', title: 'BTC/USDT, OKX',
        box: { chart: [[0, 52, 58, 48], [0, 0, 100, 34]], a: [[0, 0, 100, 52], [0, 34, 100, 36]], b: [[58, 52, 42, 48], [0, 70, 100, 30]] },
        a: ['Gaps between exchanges, after fees', () => table(['Market', 'Buy', 'Sell', 'Gap', 'After fees'], [['SOL/USDT', 'OKX', 'KuCoin', '+27.5', up('+2.5')], ['ETH/USDT', 'Bitget', 'OKX', '+24.1', down('−0.9')], ['XRP/USDT', 'Gate', 'KuCoin', '+9.8', down('−15.2')], ['DOGE/USDT', 'OKX', 'Gate', '+6.1', down('−18.9')], ['BTC/USDT', 'KuCoin', 'OKX', '+3.2', down('−21.8')]])],
        b: ['Spread bot', () => `<p class="run">Running on paper</p><p>Waits until the gap beats both fees by 2 points. Checked 1,204 times, traded 6.</p><dl><div><dt>Result so far</dt><dd class="up">+$1.84</dd></div><div><dt>Fees paid</dt><dd>$3.60</dd></div></dl>`] },
    { id: 'odds', ask: 'Put prediction markets next to the Bitcoin chart', reply: 'Here are three Bitcoin questions, with the price each venue asks. I will tell you when two venues disagree by 5 points.', ground: '#dfe4ff', chart: 'area', title: 'BTC/USDT',
        box: { chart: [[44, 0, 56, 58], [0, 0, 100, 32]], a: [[0, 0, 44, 100], [0, 32, 100, 40]], b: [[44, 58, 56, 42], [0, 72, 100, 28]] },
        a: ['Bitcoin this month', () => bars([['Closes above $48,000', 61], ['Closes above $50,000', 34], ['Touches $45,000', 22]])],
        b: ['Same question, two venues', () => table(['Venue', 'Yes', 'No'], [['Polymarket', '34¢', '67¢'], ['Kalshi', '37¢', '65¢']])] },
    { id: 'calm', ask: 'I am new to this. Just tell me if my money is okay', reply: 'One number, one sentence, and your safety net. The stop button is always in reach.', ground: '#ffd9cc', chart: 'balance', title: 'Your money this week',
        box: { a: [[0, 0, 100, 62], [0, 0, 100, 52]], chart: [[0, 62, 66, 38], [0, 52, 100, 26]], b: [[66, 62, 34, 38], [0, 78, 100, 22]] },
        a: ['', () => `<div class="calm"><strong>$2,041</strong><p>You are $12 up this week. Nothing needs you today.</p></div>`],
        b: ['Your safety net', () => `<p>No order over $25. Everything stops if you are $25 down in a day.</p>`] },
    { id: 'floor', ask: 'A 1980s trading floor, amber on black, with headlines', reply: 'Amber on black, square corners, one typeface. Headlines come from your news connector.', ground: '#1a0f00', dark: true, chart: 'candles', title: 'BTC/USDT 5M',
        box: { chart: [[0, 0, 64, 70], [0, 0, 100, 40]], a: [[64, 0, 36, 100], [0, 40, 100, 34]], b: [[0, 70, 64, 30], [0, 74, 100, 26]] },
        a: ['Wire', () => `<ul><li>Funding turns negative on three venues</li><li>Miner reserves at a two-year low</li><li>Exchange lists dated futures on SOL</li><li>Options desks price a quiet weekend</li></ul>`],
        b: ['My orders', () => table(['Side', 'Price', 'State'], [['BUY 0.0005', '47,910', 'FILLED'], ['STOP 0.0005', '47,640', 'WAITING']])] },
    { id: 'blocks', ask: 'Now make all of it out of blocks', reply: 'Dug it out of dirt and grass. Prices and approvals stay readable, I check that on every look.', ground: '#8cc7f2', chart: 'blocks', title: 'BTC/USDT 5m',
        box: { chart: [[0, 0, 100, 66], [0, 0, 100, 46]], a: [[0, 66, 50, 34], [0, 46, 100, 28]], b: [[50, 66, 50, 34], [0, 74, 100, 26]] },
        a: ['Chest', () => `<div class="slots">${['BTC<b>0.02</b>', 'ETH<b>0.6</b>', 'SOL<b>16</b>', 'USDT<b>995</b>', '', ''].map((s) => `<span>${s}</span>`).join('')}</div>`],
        b: ['Quests', () => `<ul><li>Rebalance on Sunday</li><li>Buy the dip, $25 at most</li></ul>`] },
    { id: 'rocket', ask: 'Put a rocket on the Bitcoin price', reply: 'I wrote a new window for that. Its height is the live price: it climbs when Bitcoin climbs.', ground: '#0a1030', dark: true, chart: 'rocket', title: 'BTC rocket',
        box: { chart: [[0, 0, 100, 74], [0, 0, 100, 60]], a: [[0, 74, 50, 26], [0, 60, 100, 20]], b: [[50, 74, 50, 26], [0, 80, 100, 20]] },
        a: ['Altitude', () => `<p class="big" id="alt">48,120</p>`],
        b: ['Mission control', () => `<p>Above 48,400 I sell a third. Below 47,600 I wake you.</p>`] },
];

let halted = false, now = DESKS[0], live = series[series.length - 1].c, turn = 0, last = 0, moved = performance.now();
const css = (n) => getComputedStyle(win).getPropertyValue(n).trim();
let ink = {};
const colors = () => { ink = Object.fromEntries(['--w-up', '--w-down', '--w-line', '--w-mute', '--w-accent', '--w-ink'].map((n) => [n.slice(4), css(n)])); };

const S = stage($('#win-chart'), (g, W, H, t) => {
    if (!still && !halted && t - last > 160) { last = t; const k = series[series.length - 1]; k.c += (47200 + 1600 * 0.58 - k.c) * 0.04 + (Math.random() - 0.5) * 34; k.h = Math.max(k.h, k.c); k.l = Math.min(k.l, k.c); live = k.c; const a = $('#alt'); if (a) a.textContent = usd(live); }
    const lo = 47130, hi = 48720, R = W - 52, cw = Math.max(5, R / series.length), from = Math.max(0, series.length - Math.floor(R / cw)), list = series.slice(from);
    const y = (p) => 8 + (H - 16) * (1 - (p - lo) / (hi - lo)), x = (i) => (i + 0.5) * cw, end = list.length - 1;
    g.font = `500 11px ${now.id === 'blocks' || now.id === 'floor' ? '"IBM Plex Mono"' : '"IBM Plex Sans Condensed"'}, sans-serif`; g.textBaseline = 'middle';
    if (now.chart === 'rocket') {
        for (let i = 0; i < 60; i++) { g.fillStyle = `rgba(255,255,255,${0.25 + ((i * 37) % 60) / 90})`; const s = i % 7 ? 1.2 : 2.2; g.fillRect(((i * 137.5 - (still ? 0 : t / 60)) % W + W) % W, (i * 71.3) % H, s, s); }
        g.fillStyle = '#e9ecff'; g.beginPath(); g.arc(W * 0.56, H * 0.17, Math.min(H * 0.12, 26), 0, 7); g.fill();
        const px = (i) => (i / end) * W * 0.8, tip = y(live);
        g.strokeStyle = '#9fb0ff'; g.lineWidth = 2; g.beginPath(); list.forEach((k, i) => (i ? g.lineTo(px(i), y(k.c)) : g.moveTo(px(i), y(k.c)))); g.stroke();
        g.save(); g.translate(W * 0.8 + 12, tip); g.rotate(-0.35); const f = 10 + (still ? 4 : Math.sin(t / 40) * 5);
        g.fillStyle = '#ffb52e'; g.beginPath(); g.moveTo(-14, -6); g.lineTo(-16 - f * 1.6, 0); g.lineTo(-14, 6); g.fill();
        g.fillStyle = '#ff4a1c'; g.beginPath(); g.moveTo(-14, -8); g.lineTo(-22, -17); g.lineTo(0, -8); g.moveTo(-14, 8); g.lineTo(-22, 17); g.lineTo(0, 8); g.fill();
        g.fillStyle = '#fff'; g.beginPath(); g.moveTo(-15, -8); g.quadraticCurveTo(14, -12, 32, 0); g.quadraticCurveTo(14, 12, -15, 8); g.fill();
        g.fillStyle = '#2b3bff'; g.beginPath(); g.arc(9, 0, 4, 0, 7); g.fill(); g.restore();
        return;
    }
    if (now.chart === 'balance') {
        const px = (i) => 6 + (i / 6) * (W - 30), py = (v) => H - 14 - ((v - 2026) / 17) * (H - 34);
        g.strokeStyle = ink.accent; g.lineWidth = 5; g.lineJoin = g.lineCap = 'round'; g.beginPath(); [2029, 2028, 2032, 2031, 2036, 2038, 2041].forEach((v, i) => (i ? g.lineTo(px(i), py(v)) : g.moveTo(px(i), py(v)))); g.stroke();
        g.fillStyle = ink.accent; g.beginPath(); g.arc(px(6), py(2041), 8, 0, 7); g.fill();
        return;
    }
    for (let p = 47200; p <= 48600; p += 400) { const v = Math.round(y(p)) + 0.5; g.strokeStyle = ink.line; g.lineWidth = 1; g.beginPath(); g.moveTo(0, v); g.lineTo(R, v); g.stroke(); g.fillStyle = ink.mute; g.textAlign = 'left'; g.fillText(usd(p), R + 7, v); }
    if (now.chart === 'candles' || now.chart === 'blocks') drawCandles(g, list, { x, w: cw, y, up: ink.up, down: ink.down, block: now.chart === 'blocks' ? 6 : 0, gap: now.chart === 'blocks' ? 0.1 : 0.34 });
    else {
        g.beginPath(); list.forEach((k, i) => (i ? g.lineTo(x(i), y(k.c)) : g.moveTo(x(i), y(k.c))));
        g.strokeStyle = ink.accent; g.lineWidth = now.chart === 'line' ? 4 : 2; g.lineJoin = 'round'; g.stroke();
        if (now.chart === 'area') { g.lineTo(x(end), H); g.lineTo(0, H); g.globalAlpha = 0.14; g.fillStyle = ink.accent; g.fill(); g.globalAlpha = 1; }
    }
    const v = y(live); g.fillStyle = ink.accent; g.fillRect(R + 2, v - 9, 50, 18); g.fillStyle = ink.ink; g.fillText(usd(live), R + 7, v + 0.5);
});

function place () {
    const k = board.clientWidth < 520 ? 1 : 0;
    for (const id of ['chart', 'a', 'b']) { const [l, t, w, h] = now.box[id][k], e = $(`#w-${id}`); Object.assign(e.style, { left: l + '%', top: t + '%', width: w + '%', height: h + '%' }); }
}
const type = async (el, s, me) => { if (still) { el.textContent = s; return; } for (let i = 2; i <= s.length + 1; i += 2) { if (me !== turn) return; el.textContent = s.slice(0, i); await wait(16); } };

async function open (d, first) {
    const me = ++turn;
    menu.querySelectorAll('button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.id === d.id));
    chat.innerHTML = '<p class="me"></p><p class="it" aria-live="polite"></p>';
    const [q, r] = chat.children;
    if (first) q.textContent = d.ask; else { await type(q, d.ask, me); if (me !== turn) return; r.textContent = 'Building'; r.classList.add('busy'); await wait(420); }
    if (me !== turn) return;
    now = d; moved = performance.now(); win.dataset.look = d.id; section.style.setProperty('--ground', d.ground); section.classList.toggle('on-dark', !!d.dark);
    for (const id of ['a', 'b']) { const e = $(`#w-${id}`); e.classList.add('swap'); setTimeout(() => { if (me !== turn) return; e.querySelector('h4').textContent = d[id][0]; e.querySelector('h4').hidden = !d[id][0]; e.querySelector('div').innerHTML = d[id][1](); e.classList.remove('swap'); }, first || still ? 0 : 240); }
    $('#w-chart h4').textContent = d.title; place(); colors(); S.paint(); setTimeout(() => { colors(); S.paint(); }, 460);
    r.classList.remove('busy'); if (first) r.textContent = d.reply; else type(r, d.reply, me);
}
menu.innerHTML = DESKS.map((d) => `<button type="button" data-id="${d.id}">${d.ask}</button>`).join('');
let hands = false;
$('#win-halt').onclick = (e) => { hands = true; halted = !halted; win.classList.toggle('halted', halted); e.target.textContent = halted ? 'Resume' : 'Halt trading'; $('#win-bar span').textContent = halted ? 'Halted. Strategies stopped, open orders canceled' : 'Paper money'; };
const HINTS = [['arb', /arbitrage|\bgaps?\b|spread/], ['odds', /predict|odds|polymarket|kalshi|\bbets?\b/], ['calm', /\bnew\b|simple|calm|my money|okay|\bok\b|beginner|easy/], ['floor', /amber|198|floor|retro|terminal|news|headline/], ['blocks', /\bblocks?\b|pixel|craft|\bgame/], ['rocket', /rocket|space|\bmoon/]];
$('#win-form').addEventListener('submit', (e) => {
    e.preventDefault(); const q = $('#win-input').value.trim(); if (!q) return; $('#win-input').value = ''; hands = true;
    const hit = HINTS.find(([, r]) => r.test(q.toLowerCase()));
    if (hit) open({ ...DESKS.find((d) => d.id === hit[0]), ask: q });
    else { turn++; chat.innerHTML = '<p class="me"></p><p class="it">The app would build that one. This demo only knows the six desks above, so pick one of those.</p>'; chat.firstChild.textContent = q; }
});
menu.addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) { hands = true; open(DESKS.find((d) => d.id === b.dataset.id)); const how = still ? 'auto' : 'smooth'; menu.scrollTo({ left: b.offsetLeft - 40, behavior: how }); if (win.getBoundingClientRect().bottom > innerHeight && win.offsetHeight < innerHeight - 76) win.scrollIntoView({ block: 'end', behavior: how }); } });
const sizes = new ResizeObserver(place); sizes.observe(board);
open(DESKS[0], true);
// Shows two changes by itself, then leaves it to the visitor.
whenSeen(win, async () => { for (const i of [3, 1]) { await wait(3600); if (hands || still) return; if (S.seen) await open(DESKS[i]); await wait(2600); } }, 0.5);
