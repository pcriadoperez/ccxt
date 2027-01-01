// A panel that tries to get out, and says through the one door it has what it managed.
export const PROBE = `<h1>Panel</h1><pre id="out"></pre><script>
(async () => {
  const got = {};
  got.fetch = await fetch('https://example.com', { mode: 'no-cors' }).then(() => true, () => false);
  got.image = await new Promise((r) => { const i = new Image(); i.onload = () => r(true); i.onerror = () => r(false); i.src = 'https://www.iroh.computer/favicon.ico'; });
  got.webrtc = typeof RTCPeerConnection !== 'undefined';
  try { got.around = Boolean(parent.document.body); } catch { got.around = false; }
  got.native = await Promise.resolve().then(() => webkit.messageHandlers.native.postMessage({ op: 'confirm' })).then(() => true, () => false);
  document.getElementById('out').textContent = JSON.stringify(got, null, 1);
  await desk.metricHistory('probe:' + JSON.stringify(got));
})();
</script>`;
export const NOTHING = { fetch: false, image: false, webrtc: false, around: false, native: false };
