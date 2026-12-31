// "Make it your own app": a leaning wall of real app windows. Click one to see it large, with the sentence that asks for it.
import { $, $$, still } from './market.js';

// id, use, sentence, what is in it, film?, needs the next version?
const VIEWS = [
    ['chartist', 'Chart trading', 'A big chart. Draw your levels and a plan on it', 'Floor, ceiling, stop and target are lines you can drag. The alerts under the order book wake the AI.'],
    ['aquarium', 'Just for fun', 'Turn my coins into fish. Winners swim up, losers sink', 'A window the AI writes from scratch, in a pixel look. Bigger fish are traded more.', 1],
    ['newspaper', 'Morning reading', 'Give me the market as a morning newspaper', 'A front page that writes its own headline and sets itself again when prices change.'],
    ['arbitrage', 'Arbitrage', 'Find price gaps between exchanges and trade them on paper', 'Prices compared across exchanges, with a strategy that trades the gaps on paper money.'],
    ['mixer', 'For musicians', 'I make music. Show me the market as a mixing desk', 'Faders are the change today, the lights blink with trades, and the knob is the spread.', 1],
    ['departures', 'Watching many coins', 'Show the market like an airport departures board', 'The letters flip when a price moves. The chart and the news sit underneath.', 1],
    ['odds', 'Prediction markets', 'Prediction markets for the Fed, next to Bitcoin', 'The odds of a rate decision on the same screen as the coin they move.'],
    ['space', 'With video', 'Play the view from the space station while I watch Bitcoin', 'A film from a website you allow, playing beside your chart. The footage is from NASA.', 1, 1],
    ['calm', 'New to trading', 'I am new to this. One number, and tell me if I need to do anything', 'No order book and no candles. The AI looks after the rest and writes when something needs you.'],
    ['scoreboard', 'Comparing two coins', 'Ether against Solana as a match, with a league table', 'One goal is one percent. The table sorts itself live, next to how closely the two move together.'],
    ['phosphor', 'Everything at once', 'An old green computer screen with everything on it', 'Chart, order book, funding rates, prices and headlines in one typeface and one color.'],
    ['weather', 'A quick look', 'Show me the market as a weather forecast', 'Sun for a coin that rises, storms for one that falls, with the headlines below.'],
];
const src = (id, s = '') => `media/gallery/${id}${s}`;
const wall = $('#gal-wall'), box = $('#gal-box'), stage = $('#gal-stage'), strip = $('#gal-strip'), copy = $('#gal-copy');

// ---- the wall: four columns of three
const tile = ([id, use, ask, , film], i) => `<button type="button" data-i="${i}" aria-label="${use}: ${ask}"><img src="${src(id, '-s.webp')}" width="880" height="550" alt="" loading="lazy">${film && !still ? `<video data-src="${src(id, '.mp4')}" muted loop playsinline preload="none"></video>` : ''}<span>${use}</span></button>`;
wall.innerHTML = [0, 1, 2, 3].map((c) => `<div>${VIEWS.map((v, i) => (i % 4 === c ? tile(v, i) : '')).join('')}</div>`).join('');
if (!still) {
    const io = new IntersectionObserver((list) => list.forEach(({ target: v, isIntersecting: on }) => {
        if (!on) { v.pause(); return; }
        if (!v.src) v.src = v.dataset.src;
        v.play().then(() => v.classList.add('on')).catch(() => {});
    }), { threshold: 0.15 });
    $$('video', wall).forEach((v) => io.observe(v));
}

// ---- one view, large
let at = 0;
strip.innerHTML = VIEWS.map(([id, use], i) => `<button type="button" data-i="${i}" aria-label="${use}"><img src="${src(id, '-s.webp')}" width="880" height="550" alt="" loading="lazy"></button>`).join('');
function show (i) {
    at = (i + VIEWS.length) % VIEWS.length;
    const [id, use, ask, text, film, next] = VIEWS[at];
    stage.innerHTML = film && !still
        ? `<video src="${src(id, '.mp4')}" poster="${src(id, '.webp')}" muted loop autoplay playsinline aria-label="The CCXT App showing: ${use}"></video>`
        : `<img src="${src(id, '.webp')}" width="1920" height="1200" alt="The CCXT App showing: ${use}">`;
    $('#gal-use').textContent = use; $('#gal-ask').textContent = `“${ask}”`; $('#gal-text').textContent = text;
    $('#gal-next').hidden = !next; copy.textContent = 'Copy the sentence';
    $$('button', strip).forEach((b, k) => b.setAttribute('aria-current', k === at));
    const b = strip.children[at]; strip.scrollTo({ left: b.offsetLeft - strip.clientWidth / 2 + b.offsetWidth / 2, behavior: still ? 'auto' : 'smooth' });
}
const open = (i) => { box.showModal(); show(i); };
wall.addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) open(+b.dataset.i); });
$('#gal-open').onclick = () => open(0);
strip.addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) show(+b.dataset.i); });
$('#gal-prev').onclick = () => show(at - 1); $('#gal-fwd').onclick = () => show(at + 1);
$('#gal-close').onclick = () => box.close();
box.addEventListener('click', (e) => { if (e.target === box) box.close(); });
box.addEventListener('close', () => { stage.innerHTML = ''; });
box.addEventListener('keydown', (e) => { if (e.key === 'ArrowLeft') show(at - 1); else if (e.key === 'ArrowRight') show(at + 1); });
copy.onclick = async () => {
    try { await navigator.clipboard.writeText(VIEWS[at][2]); copy.textContent = 'Copied. Paste it in the app'; } catch { const r = document.createRange(); r.selectNodeContents($('#gal-ask')); getSelection().removeAllRanges(); getSelection().addRange(r); copy.textContent = 'Selected, now copy it'; }
};
