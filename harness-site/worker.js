// Serves the live copy on Cloudflare. It does two things that plain static files cannot do there:
// - puts the installers together. A static file may hold 25 MB at most, so each one is stored in parts under /parts/.
// - adds byte ranges to the film, because Safari does not play a video without them.
const FILES = {
  'CCXT-App-Mac.dmg': { size: 150381623, parts: 6, type: 'application/x-apple-diskimage' },
  'CCXT-App-Windows.exe': { size: 142100180, parts: 6, type: 'application/vnd.microsoft.portable-executable' },
  'CCXT-App-Linux.deb': { size: 129362276, parts: 6, type: 'application/vnd.debian.binary-package' },
  'CCXT-App-Linux.AppImage': { size: 154719079, parts: 7, type: 'application/octet-stream' },
  'CCXT-App-Android.apk': { size: 34198872, parts: 2, type: 'application/vnd.android.package-archive' },
};

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url), file = url.pathname.startsWith('/get/') && FILES[url.pathname.slice(5)];
    if (file) return installer(request, env, ctx, url, file);
    if (url.pathname.startsWith('/get/')) return new Response('Not found', { status: 404 });
    return film(request, env);
  },
};

function installer(request, env, ctx, url, file) {
  const name = url.pathname.slice(5);
  const headers = { 'Content-Type': file.type, 'Content-Length': String(file.size), 'Content-Disposition': `attachment; filename="${name}"`, 'Cache-Control': 'no-cache', 'X-Robots-Tag': 'noindex', 'X-Content-Type-Options': 'nosniff' };
  if (request.method === 'HEAD') return new Response(null, { headers });
  if (request.method !== 'GET') return new Response(null, { status: 405 });
  const { readable, writable } = new FixedLengthStream(file.size);
  ctx.waitUntil((async () => {
    for (let i = 0; i < file.parts; i++) {
      const part = await env.ASSETS.fetch(new Request(`${url.origin}/parts/${name}.${i}`));
      if (!part.ok) { await writable.abort(new Error('A part is missing')); return; }
      await part.body.pipeTo(writable, { preventClose: true });
    }
    await writable.close();
  })().catch(() => {}));
  return new Response(readable, { headers });
}

async function film(request, env) {
  const res = await env.ASSETS.fetch(new Request(request.url, { method: request.method }));
  const m = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get('Range') || '');
  const headers = new Headers(res.headers); headers.set('Accept-Ranges', 'bytes');
  if (!m || res.status !== 200 || request.method !== 'GET' || (!m[1] && !m[2])) return new Response(res.body, { status: res.status, headers });
  const all = await res.arrayBuffer(), size = all.byteLength;
  const start = m[1] ? +m[1] : Math.max(0, size - +m[2]), end = m[1] && m[2] ? Math.min(+m[2], size - 1) : size - 1;
  if (start > end || start >= size) return new Response(null, { status: 416, headers: { 'Content-Range': 'bytes */' + size } });
  headers.set('Content-Range', 'bytes ' + start + '-' + end + '/' + size); headers.set('Content-Length', String(end - start + 1));
  return new Response(all.slice(start, end + 1), { status: 206, headers });
}
