// One workspace on two screens. Both canvases draw the same state, so a drag on either moves both.
import { $, $$, YOU, AI, still, usd, clamp, candles, drawCandles, stage } from './market.js';

const list = candles([[0, 0.3], [0.15, 0.55], [0.3, 0.35], [0.45, 0.7], [0.6, 0.5], [0.75, 0.85], [0.9, 0.6], [1, 0.68]], 70, { seed: 33, noise: 0.05 });
const st = { level: 47860, halted: false, order: 'waiting', armed: false }, views = [];
const LO = 47150, HI = 48900;

function view (canvas, count) {
    const s = stage(canvas, (g, W, H, t) => {
        if (!still && !st.halted && views[0]?.s === s && t - (view.t || 0) > 170) { view.t = t; const k = list[list.length - 1]; k.c += (48290 - k.c) * 0.05 + (Math.random() - 0.5) * 36; k.h = Math.max(k.h, k.c); k.l = Math.min(k.l, k.c); }
        const n = Math.min(count, list.length), part = list.slice(-n), R = W - 50, cw = R / (n + 3), y = (p) => 6 + (H - 12) * (1 - (p - LO) / (HI - LO));
        g.font = '500 11px "IBM Plex Sans Condensed", sans-serif'; g.textBaseline = 'middle'; g.textAlign = 'left';
        for (let p = 47400; p <= 48800; p += 400) { const v = Math.round(y(p)) + 0.5; g.strokeStyle = '#2a343f'; g.lineWidth = 1; g.beginPath(); g.moveTo(0, v); g.lineTo(R, v); g.stroke(); if (Math.abs(v - y(st.level)) > 16 && Math.abs(v - y(part[n - 1].c)) > 16) { g.fillStyle = '#8b99a6'; g.fillText(usd(p), R + 6, v); } }
        g.globalAlpha = st.halted ? 0.35 : 1; drawCandles(g, part, { x: (i) => (i + 0.5) * cw, w: cw, y, up: '#45b8a0', down: '#e9795d' }); g.globalAlpha = 1;
        const c = part[n - 1].c, v = y(st.level);
        if (st.order === 'filled') { g.fillStyle = '#8f99ff'; const ax = (n - 0.5) * cw, ay = y(c) + 16; g.beginPath(); g.moveTo(ax, ay - 9); g.lineTo(ax - 7, ay + 4); g.lineTo(ax + 7, ay + 4); g.fill(); }
        g.strokeStyle = YOU; g.lineWidth = 2.5; g.beginPath(); g.moveTo(0, v); g.lineTo(R, v); g.stroke();
        g.fillStyle = YOU; g.beginPath(); g.arc(R * 0.5, v, 7, 0, 7); g.fill(); g.fillRect(R + 2, v - 9, 48, 18); g.fillStyle = '#fff'; g.fillText(usd(st.level), R + 7, v + 0.5);
        g.fillStyle = '#dfe6ec'; const l = y(c); if (Math.abs(l - v) > 18) { g.fillRect(R + 2, l - 9, 48, 18); g.fillStyle = '#0f1419'; g.fillText(usd(c), R + 7, l + 0.5); }
    });
    let id = null;
    const move = (e) => { const b = canvas.getBoundingClientRect(); st.level = clamp(LO + (HI - LO) * (1 - (e.clientY - b.top - 6) / (b.height - 12)), LO + 40, HI - 40); sync(); };
    canvas.addEventListener('pointerdown', (e) => { const b = canvas.getBoundingClientRect(), v = 6 + (b.height - 12) * (1 - (st.level - LO) / (HI - LO)); if (Math.abs(e.clientY - b.top - v) > 34 && e.pointerType !== 'mouse') return; id = e.pointerId; canvas.setPointerCapture(id); move(e); });
    canvas.addEventListener('pointermove', (e) => { if (id === e.pointerId) move(e); });
    // Stops the page from scrolling only while the line itself is held.
    canvas.addEventListener('touchmove', (e) => { if (id !== null) e.preventDefault(); }, { passive: false });
    for (const n of ['pointerup', 'pointercancel']) canvas.addEventListener(n, () => { id = null; });
    canvas.addEventListener('keydown', (e) => { const d = { ArrowUp: 40, ArrowDown: -40 }[e.key]; if (d) { e.preventDefault(); st.level = clamp(st.level + d, LO + 40, HI - 40); sync(); } });
    views.push({ s, canvas });
}
view($('#mac-chart'), 70); view($('#phone-chart'), 30);

function sync () {
    const txt = { waiting: 'Needs you', filled: 'Filled', declined: 'Declined' }[st.order];
    $$('[data-order]').forEach((e) => { e.textContent = st.halted && st.order === 'waiting' ? 'Declined by halt' : txt; e.className = st.order; });
    $('#ask-card').hidden = st.order !== 'waiting' || st.halted; $('#ask-done').hidden = !$('#ask-card').hidden;
    $('#ask-done p').textContent = st.halted ? 'Trading is halted. Strategies stopped, open orders canceled.' : st.order === 'filled' ? `Filled on your computer at ${usd(st.fill)}. The stop sits at your line.` : 'Declined. Nothing was sent.';
    $('#ask-again').textContent = st.halted ? 'Resume' : 'Show another';
    $$('[data-state]').forEach((e) => { e.textContent = st.halted ? 'Halted' : 'Strategy running'; e.classList.toggle('off', st.halted); });
    $('#phone-halt').textContent = st.halted ? 'Halted' : st.armed ? 'Tap again to halt' : 'Halt'; $('#phone-halt').disabled = st.halted;
    $$('[data-level]').forEach((e) => { e.textContent = usd(st.level); });
    views.forEach((v) => { v.canvas.setAttribute('aria-valuenow', Math.round(st.level)); if (still) v.s.paint(); });
}
const act = (o) => { st.order = o; if (o === 'filled' && !st.fill) st.fill = list[list.length - 1].c; const l = $('#link'); l.classList.remove('ping'); void l.offsetWidth; l.classList.add('ping'); sync(); };
$('#ask-yes').onclick = () => act('filled'); $('#ask-no').onclick = () => act('declined');
$('#ask-again').onclick = () => { st.halted = false; st.fill = 0; act('waiting'); };
let arm = 0;
$('#phone-halt').onclick = () => { clearTimeout(arm); if (st.armed) { st.armed = false; st.halted = true; act(st.order); } else { st.armed = true; sync(); arm = setTimeout(() => { st.armed = false; sync(); }, 2600); } };
$$('#hosts button').forEach((b) => { b.onclick = () => { $$('#hosts button').forEach((o) => o.setAttribute('aria-pressed', o === b)); $('#rig').dataset.host = b.dataset.host; $('#host-note').textContent = b.dataset.note; }; });
sync();
