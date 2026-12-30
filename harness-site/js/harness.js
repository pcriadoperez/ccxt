// What a harness adds to a model: one idea picks up a price, an order, a limit and a follow-up on its way through.
import { $, $$, still, whenSeen } from './market.js';

const AIS = [['Claude', 'claude'], ['ChatGPT', 'openai'], ['Gemini', 'gemini'], ['DeepSeek', 'deepseek'], ['Grok', 'grok'], ['OpenRouter', 'openrouter'], ['Ollama', 'ollama'], ['LM Studio', 'lmstudio'], ['Your own server', '']];
const STEPS = [
    ['The AI you picked', 'On its own it only thinks and writes. It sees no live prices and cannot place an order.'],
    ['Eyes', 'Live prices, order books, news, and the lines you drew.'],
    ['Hands', 'Over 100 exchanges, charts, strategies, backtests and stops.'],
    ['Rules', 'A real account starts at $25 an order and $250 a day, and asks you first. The AI cannot change that.'],
    ['Memory and an alarm clock', 'Notes on you and on what its trades taught it. Checks in every 4 hours by day, or on a price or headline.'],
];
const SLIP = [
    ['Price', '$142.10, live'],
    ['Order', 'Buy at your line, $140.80. Stop at $138.00'],
    ['Amount', '<s>$400</s> $25, your limit'],
    ['After', 'Wakes if the stop fills. Noted: you start small'],
];
const hx = $('#hx'), ais = $('#hx-ais'), box = $('#hx-steps'), slip = $('#hx-slip'), svg = $('#hx-cables');
ais.innerHTML = AIS.map(([n, i], k) => `<button type="button" data-i="${k}" aria-pressed="${!k}">${i ? `<i style="--m:url(../media/ai/${i}.svg)"></i>` : '<i class="any"></i>'}<span>${n}</span></button>`).join('');
box.innerHTML = STEPS.map(([t, d], k) => `<li><button type="button" data-s="${k}"><b>${t}</b><span><em>${d}</em></span></button></li>`).join('');
$('dl', slip).innerHTML = SLIP.map(([t, d], k) => `<div data-s="${k + 1}"><dt>${t}</dt><dd>${d}</dd></div>`).join('');

let ai = 0, step = 0, timer = 0;
function wire () {
    const o = svg.getBoundingClientRect(); if (!o.width) return;
    svg.setAttribute('viewBox', `0 0 ${o.width} ${o.height}`);
    const at = (el, side) => { const r = el.getBoundingClientRect(); return [(side ? r.right : r.left) - o.left, r.top - o.top + r.height / 2]; };
    const curve = ([a, b], [c, d]) => `M${a} ${b}C${(a + c) / 2} ${b},${(a + c) / 2} ${d},${c} ${d}`;
    const mouth = at($('#hx-mouth')), out = $$('dl div', slip)[step - 1];
    svg.innerHTML = $$('button', ais).map((b, k) => { const d = curve(at(b, 1), mouth); return `<path class="${k === ai ? 'on' : ''}" d="${d}"/><path class="dot${k === ai ? ' on' : ''}" style="animation-delay:-${(k * 0.73) % 2.4}s" pathLength="100" d="${d}"/>`; }).join('')
        + (out ? `<path class="out" d="${curve(at($(`[data-s="${step}"]`, box), 1), at(out))}"/>` : '');
}
function show (n) {
    step = n;
    $$('button', box).forEach((b, k) => { b.setAttribute('aria-expanded', k === n); b.classList.toggle('done', k < n); });
    $$('dl div', slip).forEach((d, k) => { d.classList.toggle('in', k < n); d.classList.toggle('now', k === n - 1); });
    slip.classList.toggle('ready', n === STEPS.length - 1);
    $('#hx-state').textContent = ['Just an idea. Nobody can trade this.', 'Now it knows the price.', 'Now it is a real order, with a way out.', 'The app refused $400. Now it fits.', 'Waiting for your yes.'][n];
    wire();
}
function choose (n) {
    ai = n; $$('button', ais).forEach((b, k) => b.setAttribute('aria-pressed', k === n));
    $('#hx-who').textContent = AIS[n][0]; wire();
}
ais.onclick = (e) => { const b = e.target.closest('button'); if (!b) return; choose(+b.dataset.i); document.dispatchEvent(new CustomEvent('ai', { detail: AIS[ai][1] ? AIS[ai][0] : 'Any OpenAI-compatible server' })); };
box.onclick = (e) => { const b = e.target.closest('button'); if (b) { clearInterval(timer); show(+b.dataset.s); } };
new ResizeObserver(wire).observe(hx); box.addEventListener('transitionend', wire); document.fonts?.ready.then(wire);
choose(0); show(still ? STEPS.length - 1 : 0);
if (!still) whenSeen(hx, () => { clearInterval(timer); timer = setInterval(() => { if (step === 0) choose((ai + 1) % 4); show((step + 1) % STEPS.length); }, 2900); });
