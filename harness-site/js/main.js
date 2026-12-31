// Venues, connectors, privacy map, words/code slider, downloads.
import { $, $$, still, whenSeen } from './market.js';
import { VENUES } from './venues-data.js';

// ---- venues
const KINDS = [['', 'Everything'], ['s', 'Spot'], ['m', 'Margin'], ['p', 'Perpetuals'], ['f', 'Dated futures'], ['o', 'Options'], ['e', 'Prediction markets']];
const NOTES = { s: 'Buy and own the coin itself.', m: 'Buy with borrowed money. Losses grow too.', p: 'Bet on the price going up or down, with no end date.', f: 'Agree on a price now, settle on a set date.', o: 'Pay for the right to buy or sell later at a set price.', e: 'Trade the odds of real events, from rate decisions to Bitcoin closing above a level.' };
const KNOWN = 'Binance,Bitfinex,Bitget,Bitstamp,Bybit,Coinbase Advanced,Crypto.com,Deribit,dYdX,Gate,Gemini,HTX,Hyperliquid,Kalshi,Kraken,KuCoin,Lighter,MEXC Global,OKX,Paradex,Polymarket,Predict.fun,Upbit,WOO X'.split(',');
const wall = $('#wall'), count = $('#venue-n');
wall.innerHTML = VENUES.map(([n, k]) => `<li data-k="${k}"${KNOWN.includes(n) ? ' class="known"' : ''}>${n}</li>`).join('');
$('#kinds').innerHTML = KINDS.map(([k, n], i) => `<button type="button" data-k="${k}" aria-pressed="${!i}">${n}</button>`).join('');
$('#kinds').onclick = (e) => {
    const b = e.target.closest('button'); if (!b) return;
    const from = new Map([...wall.children].map((li) => [li, li.getBoundingClientRect()]));
    $$('#kinds button').forEach((o) => o.setAttribute('aria-pressed', o === b));
    let c = 0; for (const li of wall.children) { const on = li.dataset.k.includes(b.dataset.k); li.classList.toggle('dim', !on); c += on; }
    wall.classList.toggle('picked', !!b.dataset.k); count.textContent = c; $('#kind-note').textContent = NOTES[b.dataset.k] ?? '';
    if (!still) for (const [li, o] of from) { const r = li.getBoundingClientRect(); if (r.width && o.width) li.animate([{ transform: `translate(${o.left - r.left}px, ${o.top - r.top}px)` }, { transform: 'none' }], { duration: 480, easing: 'cubic-bezier(.3,.9,.3,1)' }); }
};
$('#wall-all').onclick = () => wall.classList.add('all');
count.textContent = VENUES.length;

// ---- connectors: each plugged source adds a clause to one instruction
const PLUGS = [
    { id: 'news', name: 'Trump’s posts', clause: 'When Trump posts about tariffs', on: true },
    { id: 'chain', name: 'On-chain data', clause: 'and a large wallet moves coins to an exchange', on: true },
    { id: 'cal', name: 'Your calendar', clause: 'unless I am in a meeting' },
    { id: 'sheet', name: 'A spreadsheet', clause: 'write the reason in my trading journal' },
    { id: 'own', name: 'Your own server', clause: 'but score it with my model first' },
];
const jacks = $('#jacks'), rule = $('#rule'), cables = $('#cables');
jacks.innerHTML = PLUGS.map((p) => `<button type="button" data-id="${p.id}" aria-pressed="${!!p.on}"><i></i>${p.name}</button>`).join('');
function patch () {
    const get = (id) => PLUGS.find((p) => p.id === id), rows = [], tail = [];
    const add = (to, id, text) => { if (get(id).on) to.push([text ?? get(id).clause, id]); };
    add(rows, 'news'); add(rows, 'chain', get('news').on ? undefined : 'When a large wallet moves coins to an exchange');
    if (!rows.length) rows.push(['When Bitcoin drops 3% in an hour']);
    rows[rows.length - 1][0] += ',';
    tail.push(['short Bitcoin with $25']); add(tail, 'own'); add(tail, 'cal'); tail[tail.length - 1][0] += '.';
    if (get('sheet').on) tail.push(['Then'], [get('sheet').clause + '.', 'sheet']);
    rule.innerHTML = [...rows, ...tail].map(([t, id]) => (id ? `<mark data-id="${id}">${t}</mark>` : `<span>${t}</span>`)).join('');
    requestAnimationFrame(wire);
}
function wire () {
    const o = cables.getBoundingClientRect(); if (!o.width) return;
    cables.setAttribute('viewBox', `0 0 ${o.width} ${o.height}`);
    cables.innerHTML = $$('mark', rule).map((m) => {
        const a = $(`[data-id=${m.dataset.id}] i`, jacks).getBoundingClientRect(), b = m.getClientRects()[0];
        const x1 = a.left + a.width / 2 - o.left, y1 = a.top + a.height / 2 - o.top, x2 = b.left - o.left - 3, y2 = b.top + b.height / 2 - o.top, sag = Math.abs(y2 - y1) * 0.2 + 46;
        return `<path d="M${x1} ${y1}C${x1 + 90} ${y1 + sag},${x2 - 90} ${y2 + sag},${x2} ${y2}"/><circle cx="${x2}" cy="${y2}" r="6"/>`;
    }).join('');
}
jacks.onclick = (e) => { const b = e.target.closest('button'); if (!b) return; const p = PLUGS.find((x) => x.id === b.dataset.id); p.on = !p.on; b.setAttribute('aria-pressed', p.on); patch(); };
patch();

// ---- privacy: which model, and what leaves the computer
const MODELS = [
    { name: 'Claude' }, { name: 'ChatGPT' }, { name: 'Gemini' }, { name: 'DeepSeek' }, { name: 'Grok' }, { name: 'OpenRouter' }, { name: 'Ollama', local: true }, { name: 'LM Studio', local: true }, { name: 'Any OpenAI-compatible server' },
];
const map = $('#map'), lines = $('#map-lines');
$('#models').innerHTML = MODELS.map((m, i) => `<button type="button" data-i="${i}" aria-pressed="${!i}">${m.name}</button>`).join('');
function model (i) {
    const m = MODELS[i]; $$('#models button').forEach((b, k) => b.setAttribute('aria-pressed', k === i));
    map.dataset.ai = m.local ? 'in' : 'out'; $('#ai-node b').textContent = m.name;
    $('#ai-node span').textContent = m.local ? 'Runs on your own chip' : 'Thinks, never holds a key';
    $('#model-note').textContent = m.local ? 'A model on your own computer: nothing you type goes to an AI company.' : m.name.startsWith('Any') ? 'Your messages go to that server, wherever you host it. Your keys do not.' : `A cloud model: your messages go to ${m.name}. Your keys do not.`;
    $(m.local ? '#zone-in' : '#zone-out').append($('#ai-node'));
    $('#leaves').innerHTML = [['Signed orders', 'to the exchanges you connect'], m.local ? null : ['Your messages and what the AI looks up', `to ${m.name === 'Any OpenAI-compatible server' ? 'the server you typed in' : m.name}`], ['The screen, encrypted', 'to your own phone, if you pair one']].filter(Boolean).map(([a, b]) => `<li><b>${a}</b> ${b}</li>`).join('');
    requestAnimationFrame(links);
}
function links () {
    const o = map.getBoundingClientRect(); lines.setAttribute('viewBox', `0 0 ${o.width} ${o.height}`);
    const box = (id) => { const r = $(id).getBoundingClientRect(); return { l: r.left - o.left, r: r.right - o.left, t: r.top - o.top, b: r.bottom - o.top, x: r.left - o.left + r.width / 2, y: r.top - o.top + r.height / 2 }; };
    const app = box('#app-node'), join = (id, c) => {
        const b = box(id);
        let d;
        if (b.l > app.r) { const m = (app.r + b.l) / 2; d = `M${app.r} ${app.y}C${m} ${app.y},${m} ${b.y},${b.l} ${b.y}`; }
        else if (b.r < app.l) { const m = (app.l + b.r) / 2; d = `M${b.r} ${b.y}C${m} ${b.y},${m} ${app.y},${app.l} ${app.y}`; }
        else { const y1 = b.t > app.b ? app.b : app.t, y2 = b.t > app.b ? b.t : b.b, m = (y1 + y2) / 2; d = `M${app.x} ${y1}C${app.x} ${m},${b.x} ${m},${b.x} ${y2}`; }
        return `<path class="${c}" d="${d}"/>`;
    };
    lines.innerHTML = join('#key-node', 'still') + join('#ai-node', 'flow') + join('#ex-node', 'flow') + join('#ph-node', 'flow');
}
$('#models').onclick = (e) => { const b = e.target.closest('button'); if (b) model(+b.dataset.i); };
model(0);
document.addEventListener('ai', (e) => model(MODELS.findIndex((m) => m.name === e.detail)));
const shapes = new ResizeObserver(() => { links(); wire(); }); shapes.observe(map); shapes.observe($('#patch'));
document.fonts?.ready.then(() => { links(); wire(); });

// ---- words and code: each phrase lights the lines behind it
const pair = $('#pair'), parts = $$('.words [data-k]', pair);
let step = 0, timer = 0;
const light = (k) => $$('[data-k]', pair).forEach((e) => { e.classList.toggle('on', e.dataset.k === k); if (e.tagName === 'BUTTON') e.setAttribute('aria-pressed', e.dataset.k === k); });
const pick = (e) => { const b = e.target.closest('[data-k]'); if (b) { clearInterval(timer); light(b.dataset.k); } };
for (const n of ['click', 'pointerover', 'focusin']) pair.addEventListener(n, pick);
light('line');
if (!still) whenSeen(pair, () => { timer = setInterval(() => { step = (step + 1) % parts.length; light(parts[step].dataset.k); }, 1900); });

// ---- film
const film = $('#film'), play = $('#film-play');
play.onclick = () => { play.hidden = true; film.controls = true; film.play().catch(() => { play.hidden = false; }); };

// ---- downloads. Team preview: the desktop files download, the Android file is one step further, the iPhone app is not out.
const GET = 'https://ccxt-app.pablo-18c.workers.dev/get/';
const ua = navigator.userAgent, os = /android/i.test(ua) ? 'android' : /iphone|ipad/i.test(ua) || (/macintosh/i.test(ua) && navigator.maxTouchPoints > 1) ? 'ios' : /windows/i.test(ua) ? 'win' : /linux/i.test(ua) ? 'linux' : 'mac';
$$('[data-main]').forEach((b) => { const w = { win: 'Windows', linux: 'Linux', mac: 'Mac' }[os]; if (!w) return; b.querySelector('span').textContent = `Download for ${w}`; b.dataset.get = os; b.querySelector('use').setAttribute('href', os === 'mac' ? '#i-apple' : `#i-${os}`); });
const mobile = os === 'ios' || os === 'android';
if (mobile) document.body.dataset.os = os;
const PREVIEW = 'This is an early preview for the team. Stay on paper money or a demo account.';
const APPS = {
    mac: { file: 'CCXT-App-Mac.dmg', title: 'Your Mac download has started', away: 'This one is for a Mac', size: '150 MB', steps: ['Needs an Apple silicon Mac (M1 or newer).', 'Open the file and drag the app to Applications. It is still called CCXT Harness.', 'The first start is blocked, because Apple has not checked this preview. Open System Settings, Privacy &amp; Security, and choose <b>Open Anyway</b>.'] },
    win: { file: 'CCXT-App-Windows.exe', title: 'Your Windows download has started', away: 'This one is for a Windows computer', size: '142 MB', steps: ['Needs 64-bit Windows.', 'Open the file. If Windows shows a warning, choose <b>More info</b>, then <b>Run anyway</b>. The preview is not signed yet.', 'The app is still called CCXT Harness.'] },
    linux: { file: 'CCXT-App-Linux.deb', label: '.deb, 129 MB', alt: 'CCXT-App-Linux.AppImage', altLabel: 'AppImage, 155 MB', ask: true, title: 'Pick your Linux file', away: 'This one is for a Linux computer', steps: ['Needs a 64-bit Intel or AMD computer.', '<b>.deb</b> is for Ubuntu, Debian and Mint. Open it with your software installer.', '<b>AppImage</b> is for other systems. Allow it to run in the file’s properties, then open it.', 'The app is still called CCXT Harness.'] },
    ios: { title: 'The iPhone app is coming soon', text: 'It is not in the App Store yet. On the team? Ask Pablo for it.' },
    android: { file: 'CCXT-App-Android.apk', title: 'Not on Google Play yet', size: '34 MB', text: 'Wait for Pablo to publish it there, ask Pablo, or install the file yourself:', steps: ['Needs Android 11 or newer. Open this page on the phone, download the file and allow the install.', 'Install the computer app first. There, open Settings, Phone, choose <b>Connect a phone</b> and scan the code. Never share the code: whoever scans it can trade.', 'When the Play Store version comes, remove this one once and connect again.'] },
};
const split = $('#split'), more = $('#split-more'), list = $('#split-menu');
const menu = (open) => { list.hidden = !open; more.setAttribute('aria-expanded', open); };
more.onclick = () => menu(list.hidden);
document.addEventListener('pointerdown', (e) => { if (!split.contains(e.target)) menu(false); });
split.addEventListener('focusout', (e) => { if (e.relatedTarget && !split.contains(e.relatedTarget)) menu(false); });
split.addEventListener('keydown', (e) => {
    if (list.hidden) return;
    const items = $$('#split-menu button'), at = items.indexOf(document.activeElement);
    if (e.key === 'Escape') { menu(false); more.focus(); }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); items.at(e.key === 'ArrowDown' ? (at + 1) % items.length : at < 0 ? -1 : at - 1).focus(); }
});
const box = $('#soon');
document.addEventListener('click', (e) => {
    const b = e.target.closest('[data-get]'); if (!b) return;
    e.preventDefault();
    menu(false);
    const a = APPS[b.dataset.get], now = a.away && !mobile && !a.ask;
    $('#soon-t').textContent = a.away && mobile ? a.away : a.title;
    $('#soon-b').innerHTML = `${a.away && mobile ? '<p>Open this page on that computer to install it.</p>' : a.text ? `<p>${a.text}</p>` : ''}${a.steps ? `<ol>${a.steps.map((s) => `<li>${s}</li>`).join('')}</ol><p class="note">${PREVIEW}</p>` : ''}`;
    const link = $('#soon-get'); link.hidden = !a.file;
    if (a.file) { link.href = GET + a.file; link.textContent = now ? 'Download again' : a.ask ? a.label : a.away ? `Download here anyway, ${a.size}` : `Download the APK, ${a.size}`; link.classList.toggle('line', !!a.away && !a.ask); }
    const alt = $('#soon-alt'); alt.hidden = !a.alt; if (a.alt) { alt.href = GET + a.alt; alt.textContent = a.altLabel; }
    box.showModal(); if (now) location.href = GET + a.file;
});
box.addEventListener('click', (e) => { if (e.target === box || e.target.closest('button')) box.close(); });

// ---- menu
const nav = $('header nav'), burger = $('#burger');
burger.onclick = () => { const o = nav.classList.toggle('open'); burger.setAttribute('aria-expanded', o); };
nav.addEventListener('click', () => { nav.classList.remove('open'); burger.setAttribute('aria-expanded', false); });
