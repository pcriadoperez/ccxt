// Serves the live copy on Cloudflare. Adds byte ranges to the film: Safari does not play a video without them.
export default {
  async fetch(request, env) {
    const res = await env.ASSETS.fetch(new Request(request.url, { method: request.method }));
    const m = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get('Range') || '');
    const headers = new Headers(res.headers); headers.set('Accept-Ranges', 'bytes');
    if (!m || res.status !== 200 || request.method !== 'GET' || (!m[1] && !m[2])) return new Response(res.body, { status: res.status, headers });
    const all = await res.arrayBuffer(), size = all.byteLength;
    const start = m[1] ? +m[1] : Math.max(0, size - +m[2]), end = m[1] && m[2] ? Math.min(+m[2], size - 1) : size - 1;
    if (start > end || start >= size) return new Response(null, { status: 416, headers: { 'Content-Range': 'bytes */' + size } });
    headers.set('Content-Range', 'bytes ' + start + '-' + end + '/' + size); headers.set('Content-Length', String(end - start + 1));
    return new Response(all.slice(start, end + 1), { status: 206, headers });
  },
};
