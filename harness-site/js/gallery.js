// "Make it your own app": a leaning wall of real app windows. Click one to see it large, with the sentence that asks for it.
import { $, $$, still } from './market.js';

// id, use, title, text to paste, what is in it, film?, needs the next version?
// The texts were tried in the real app with several AI models. Try one again before changing it: README.md.
const VIEWS = [
    ['chartist', 'Chart trading', 'A big chart with levels and a plan', 'Give me one big Bitcoin chart with 15 minute candles, a 50 EMA and RSI, on a dark screen. Draw the floor and the ceiling of the last three days as zones, and one trade plan with its entry, stop and target. Set an alert that wakes you at each zone. The chart takes most of the screen, with the order book and the alerts on the right and my orders and portfolio below.', 'Floor, ceiling, stop and target are lines you can drag. The alerts under the order book wake the AI.'],
    ['aquarium', 'Just for fun', 'Every coin is a fish', 'Turn the market into a pixel art aquarium, and restyle the whole app to match: deep blue water colors, pixel font, blocks. Each of the 12 biggest coins is a fish in its own color, bigger when it trades more. Today’s winners swim near the surface and losers sink to the sand, with seaweed, bubbles and a treasure chest. Write the name and today’s change under each fish. The tank fills the top two thirds of the screen, with a watchlist and my portfolio below.', 'A window the AI writes from scratch, in a pixel look. Bigger fish are traded more.', 1],
    ['newspaper', 'Morning reading', 'The market as a morning paper', 'Make the market into the front page of an old printed newspaper, and restyle the whole app to match: cream paper, black ink, square corners. Give it a big serif name, a headline about today’s biggest story, an engraved black and white Bitcoin chart, two columns of text, short stories on five other coins and a price table at the bottom. Prices, chart and headline stay live. Large enough to read, on one page that fills the whole screen without scrolling.', 'A front page that writes its own headline and sets itself again when prices change.'],
    ['arbitrage', 'Arbitrage', 'Price gaps between exchanges', 'Find price gaps between OKX and KuCoin for Bitcoin, Ether, Solana, XRP and Dogecoin, and trade them on paper, $300 at a time, only when the gap beats both fees. Restyle the app in dark petrol with amber. Fill the screen with the gap table, the live gap after fees, the running strategy, a Bitcoin chart and my portfolio.', 'Prices compared across exchanges, with a strategy that trades the gaps on paper money.'],
    ['mixer', 'For musicians', 'The market as a mixing desk', 'I make music. Show me the market as a studio mixing desk, and restyle the whole app to match: light gray like real hardware, with orange accents. One channel strip for each of ten coins: the fader is today’s change, the tall LED meter lights up green, yellow and red with the trades right now, and the knob is the spread. Write the change and the price under each fader. The desk fills the top half of the screen, with a Bitcoin chart and the order book below.', 'Faders are the change today, the lights blink with trades, and the knob is the spread.', 1],
    ['departures', 'Watching many coins', 'The market as a departures board', 'Show the market as an airport departures board, and restyle the whole app to match: black, with a yellow header and a monospaced font. The columns fill the full width. Each of 11 coins is a flight with its full name, price, change today, a gate and a remark: boarding when it rises, on time when it is flat, delayed or canceled when it falls. Large letters, and every letter sits on its own split-flap tile and flips when it changes. The board fills the top two thirds of the screen, with a Bitcoin chart and the news below.', 'The letters flip when a price moves. The chart and the news sit underneath.', 1],
    ['odds', 'Prediction markets', 'Fed odds next to Bitcoin', 'Show me what Polymarket says about the next Fed meeting, next to Bitcoin. Restyle the whole app in light lavender with purple. Put the odds of a hike, no change and a cut, in every size, as bars on the left and a Bitcoin chart on the right, with Fed news and a watchlist below, so the screen is full.', 'The odds of a rate decision on the same screen as the coin they move.'],
    ['space', 'With video', 'The view from the space station', 'Play this NASA film of the Earth from the space station while I watch Bitcoin: https://archive.org/download/SevenBillionDreams/Seven%20Billion%20Dreams_web.mp4 Use a plain video element, muted, looping and starting at 62 seconds, across the full width of the top half, with the live Bitcoin price in large letters over it. Below it put a Bitcoin chart and a watchlist. Restyle the whole app in dark night blue.', 'A film from a website you allow, playing beside your chart. The footage is from NASA.', 1, 1],
    ['calm', 'New to trading', 'One number, and nothing else', 'I am new to this. Build me a calm screen with one single window that fills it without scrolling, everything centered, with a greeting, my total money as one very large number, a sentence that says if I need to do anything, and a simple line of Bitcoin over two days. No order book, no candles, no tables. Restyle the whole app in soft peach with dark brown text and an elegant serif number.', 'No order book and no candles. The AI looks after the rest and writes when something needs you.'],
    ['scoreboard', 'Comparing two coins', 'Ether against Solana', 'Show Ether against Solana as a football match, and restyle the whole app like a stadium: dark green with a yellow scoreboard. One goal is one percent of change in the last 24 hours, so the score has decimals. Under the big score put a league table of 11 coins sorted by today’s change, with price and volume. On the right put a comparison of Ether and Solana above an Ether chart. Fill the whole screen without scrolling.', 'One goal is one percent. The table sorts itself live, next to how closely the two move together.'],
    ['phosphor', 'Everything at once', 'An old green computer screen', 'Make the whole app look like an old green computer screen: black glass, shades of green only, monospaced font, scanlines. Put everything on it so the screen is full: a Bitcoin chart, the order book, a watchlist, funding rates and the news.', 'Chart, order book, funding rates, prices and headlines in one typeface and one color.'],
    ['weather', 'A quick look', 'The market as a weather forecast', 'Show me the market as a weather forecast, and restyle the whole app like a bright weather map: sky blue and white. One degree is one percent of change today. Bitcoin gets a big card with a large sun, cloud or storm icon and its temperature, and 12 other coins get small cards with drawn icons. It fills the top two thirds of the screen without scrolling, with a Bitcoin chart and the news below.', 'Sun for a coin that rises, storms for one that falls, with the headlines below.'],
];
const src = (id, s = '') => `media/gallery/${id}${s}`;
const wall = $('#gal-wall'), box = $('#gal-box'), stage = $('#gal-stage'), strip = $('#gal-strip'), copy = $('#gal-copy');

// ---- the wall: four columns of three
const tile = ([id, use, title, , , film], i) => `<button type="button" data-i="${i}" aria-label="${use}: ${title}"><img src="${src(id, '-s.webp')}" width="880" height="550" alt="" loading="lazy">${film && !still ? `<video data-src="${src(id, '.mp4')}" muted loop playsinline preload="none"></video>` : ''}<span>${use}</span></button>`;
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
    const [id, use, title, ask, text, film, next] = VIEWS[at];
    stage.innerHTML = film && !still
        ? `<video src="${src(id, '.mp4')}" poster="${src(id, '.webp')}" muted loop autoplay playsinline aria-label="The CCXT App showing: ${use}"></video>`
        : `<img src="${src(id, '.webp')}" width="1920" height="1200" alt="The CCXT App showing: ${use}">`;
    $('#gal-use').textContent = use; $('#gal-title').textContent = title; $('#gal-ask').textContent = ask; $('#gal-ask').scrollTop = 0; $('#gal-text').textContent = text;
    $('#gal-next').hidden = !next; copy.textContent = 'Copy the text';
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
    try { await navigator.clipboard.writeText(VIEWS[at][3]); copy.textContent = 'Copied. Paste it in the app'; } catch { const r = document.createRange(); r.selectNodeContents($('#gal-ask')); getSelection().removeAllRanges(); getSelection().addRange(r); copy.textContent = 'Selected, now copy it'; }
};
