// The iPhone app in the simulator, against a real engine on this Mac. Needs Xcode. Run with: npm run test:ios
// SHOTS=<folder> says where the pictures go. DEVICE names another simulator.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Engine } from '../src/engine/engine';
import { mockModel } from './mock-model';

const root = path.join(import.meta.dirname, '..');
const shots = process.env.SHOTS ?? path.join(root, 'ios/build/shots');
const id = 'com.ccxt.phone';
const sh = (cmd: string, args: string[], env = {}) => execFileSync(cmd, args, { env: { ...process.env, ...env }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1e9 });
const simctl = (...args: string[]) => sh('xcrun', ['simctl', ...args]);
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const until = async (look: () => unknown, what: string, ms = 60_000) => { const end = Date.now() + ms; while (!look()) { if (Date.now() > end) throw new Error(`never happened: ${what}`); await wait(100); } };

const all = Object.values(JSON.parse(simctl('list', 'devices', 'available', '-j')).devices).flat() as any[];
const device = all.find((d) => (process.env.DEVICE ? d.name === process.env.DEVICE : /^iPhone/.test(d.name)))!;
assert.ok(device, 'no iPhone simulator is installed');
if (device.state !== 'Booted') simctl('boot', device.udid);
simctl('bootstatus', device.udid);
fs.mkdirSync(shots, { recursive: true });
const shot = (name: string) => simctl('io', device.udid, 'screenshot', path.join(shots, `${name}.png`));

const model = await mockModel({ 'hello from the computer': [{ text: 'Hello. This answer appears on the computer and on the phone.' }] });
const events: [string, any][] = [];
const engine = new Engine(fs.mkdtempSync(path.join(os.tmpdir(), 'harness-ios-')), {}, path.join(root, 'playbooks'), (e, p) => events.push([e, p]));
const asked: string[] = [];
// A panel that tries to get out, and says through the one door it has what it managed.
const PROBE = `<h1>Panel</h1><pre id="out"></pre><script>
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
let probed = '';
for (const [name, work] of Object.entries(engine.rpc) as [string, any][]) (engine.rpc as any)[name] = (args: any) => { asked.push(name); if (String(args?.id).startsWith('probe:')) probed = args.id.slice(6); return work(args); };
let failed = false;
try {
  engine.rpc.saveProvider({ provider: { id: 'm', name: 'Mock', kind: 'openai', baseUrl: model.url, model: 'scripted' } });
  const desk = (engine as any).desks[0];
  const panel = (engine as any).savePanel(undefined, 'Probe', PROBE);
  Object.assign(desk, { widgets: [
    { id: 'a', kind: 'chart', props: { exchange: 'kraken', symbol: 'BTC/USD', timeframe: '15m' }, x: 0, y: 0, w: 8, h: 9 },
    { id: 'b', kind: 'panel', props: { id: panel.id }, x: 0, y: 9, w: 8, h: 6 },
    { id: 'c', kind: 'portfolio', props: {}, x: 8, y: 0, w: 4, h: 6 },
  ] });
  await engine.rpc.phonePair({});
  console.log('relay:', engine.remote.view().reachable ? 'reachable' : 'not reachable');
  simctl('uninstall', device.udid, id); // an earlier run may have left it paired
  simctl('install', device.udid, path.join(root, 'ios/build/Build/Products/Debug-iphonesimulator/CCXT.app'));
  sh('xcrun', ['simctl', 'launch', '--terminate-running-process', device.udid, id], { SIMCTL_CHILD_PAIR_CODE: engine.remote.view().pairing!.text });
  await until(() => Object.keys(engine.remote.view().online).length, 'the phone connecting');
  console.log('ok    the app pairs by itself with the code');
  await until(() => asked.includes('subscribe'), 'the phone asking for live prices');
  console.log('ok    it shows the desk and asks for live prices');
  await until(() => probed, 'the panel running');
  assert.deepEqual(JSON.parse(probed), { fetch: false, image: false, webrtc: false, around: false, native: false });
  console.log('ok    a panel runs, and cannot reach the network, the app around it or the iPhone');
  await engine.rpc.chat({ deskId: desk.id, text: 'hello from the computer' });
  await wait(6000);
  shot('1-desk');
  simctl('launch', device.udid, 'com.apple.Preferences'); // the app goes to the background
  await until(() => !Object.keys(engine.remote.view().online).length, 'the line ending with the app asleep');
  sh('xcrun', ['simctl', 'launch', device.udid, id]);
  await until(() => Object.keys(engine.remote.view().online).length, 'the phone coming back');
  console.log('ok    it comes back by itself, without a code');
  sh('xcrun', ['simctl', 'launch', '--terminate-running-process', device.udid, id]);
  await wait(1500);
  await until(() => Object.keys(engine.remote.view().online).length, 'the phone after a restart');
  await wait(3000);
  shot('2-after-restart');
  console.log('ok    it also does after a restart');
  engine.rpc.phoneRemove({ id: engine.settings.remote!.phones[0].id });
  await wait(2000);
  shot('3-removed');
} catch (e) {
  failed = true;
  console.error(e);
  try { shot('failed'); } catch { /* the simulator is gone */ }
}
await engine.close();
model.close();
process.exit(failed ? 1 : 0);
