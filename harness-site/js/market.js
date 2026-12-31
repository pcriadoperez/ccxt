// Shared helpers: made-up prices, candle drawing, canvases that only run while visible.
export const YOU = '#ff4a1c', AI = '#2b3bff';
export const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
export const $ = (s, el = document) => el.querySelector(s);
export const $$ = (s, el = document) => [...el.querySelectorAll(s)];
export const usd = (n, d = 0) => n.toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
export const wait = (ms) => new Promise((r) => setTimeout(r, still ? 0 : ms));
export const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

export function rng (seed) {
    return () => {
        seed = (seed + 0x6d2b79f5) | 0;
        let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

// Candles that follow a hand-drawn path of [x, y] points, both from 0 to 1.
export function candles (path, n, { base = 47200, span = 1600, noise = 0.035, seed = 7 } = {}) {
    const r = rng(seed), out = [];
    const at = (x) => {
        const k = Math.max(1, path.findIndex((p) => p[0] >= x));
        const [a, b] = [path[k - 1], path[k]];
        const t = (x - a[0]) / (b[0] - a[0]), s = t * t * (3 - 2 * t);
        return a[1] + (b[1] - a[1]) * s;
    };
    let prev = at(0);
    for (let i = 0; i < n; i++) {
        const c = at(i / (n - 1)) + (r() - 0.5) * noise * 2;
        const hi = Math.max(prev, c) + r() * noise * 0.9, lo = Math.min(prev, c) - r() * noise * 0.9;
        out.push({ o: base + prev * span, c: base + c * span, h: base + hi * span, l: base + lo * span, v: 0.3 + r() * 0.7 });
        prev = c;
    }
    return out;
}

export function drawCandles (g, list, { x, w, y, up, down, hollow, gap = 0.34, block = 0 }) {
    const q = (v) => (block ? Math.round(v / block) * block : Math.round(v) + 0.5);
    list.forEach((k, i) => {
        const rise = k.c >= k.o, cx = Math.round(x(i)) + 0.5, bw = Math.max(1, Math.round(w * (1 - gap)));
        const top = q(y(Math.max(k.o, k.c))), h = Math.max(block || 1, q(y(Math.min(k.o, k.c))) - top);
        g.strokeStyle = g.fillStyle = rise ? up : down;
        g.lineWidth = block ? Math.max(2, block / 3) : 1;
        g.beginPath();
        g.moveTo(cx, y(k.h)); g.lineTo(cx, rise && hollow ? top : y(k.l));
        if (rise && hollow) { g.moveTo(cx, top + h); g.lineTo(cx, y(k.l)); }
        g.stroke();
        const bx = Math.round(cx - bw / 2) + (hollow ? 0 : 0.5) - 0.5;
        if (rise && hollow) { g.strokeRect(bx + 0.5, top, bw, h); } else { g.fillRect(bx, top, bw + (hollow ? 1 : 0), h); }
    });
}

// Fits a canvas to its box and calls draw(g, width, height, time) while it is on screen.
export function stage (canvas, draw, { loop = true } = {}) {
    const g = canvas.getContext('2d');
    let W = 0, H = 0, seen = false, raf = 0;
    const paint = (t = performance.now()) => {
        if (W < 120 || H < 60) return; // before the styles arrive
        const d = Math.min(devicePixelRatio || 1, 2);
        g.setTransform(d, 0, 0, d, 0, 0);
        g.clearRect(0, 0, W, H);
        draw(g, W, H, t);
    };
    const run = (t) => { raf = 0; paint(t); if (seen && loop && !still) raf = requestAnimationFrame(run); };
    const size = () => {
        const b = canvas.getBoundingClientRect(), d = Math.min(devicePixelRatio || 1, 2);
        const w = canvas.clientWidth || b.width, h = canvas.clientHeight || b.height;
        if (w === W && h === H) return;
        W = w; H = h; canvas.width = Math.round(W * d); canvas.height = Math.round(H * d); paint();
    };
    const sizes = new ResizeObserver(size); sizes.observe(canvas);
    const views = new IntersectionObserver((e) => { seen = e[e.length - 1].isIntersecting; if (seen && !raf) raf = requestAnimationFrame(run); }, { rootMargin: '80px' });
    views.observe(canvas);
    document.fonts?.ready.then(() => paint());
    return { paint, get W () { return W; }, get H () { return H; }, get seen () { return seen; } };
}

// Runs fn once, the first time el is well inside the window.
export function whenSeen (el, fn, threshold = 0.35) {
    const io = new IntersectionObserver((e) => { if (e.some((x) => x.isIntersecting)) { io.disconnect(); fn(); } }, { threshold });
    io.observe(el);
}
