// The Android app in a running emulator or on a phone with USB debugging, against a real engine on this computer.
// Everything is done by touch, as a person would. Run with: npm run test:android. SHOTS=<folder> says where the pictures go.
// It removes the app first, and on an emulator it sets a screen lock (PIN 1234) for a moment.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Engine } from '../src/engine/engine';
import { mockModel } from './mock-model';
import { NOTHING, PROBE } from './probe';

const root = path.join(import.meta.dirname, '..');
const shots = process.env.SHOTS ?? path.join(root, 'android/build/shots');
const apk = path.join(root, 'android/app/build/outputs/apk/release/app-release.apk');
const id = 'com.ccxt.phone';
const adb = (...args: string[]) => execFileSync('adb', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 1e9 });
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const until = async (look: () => unknown, what: string, ms = 60_000) => { const end = Date.now() + ms; while (!look()) { if (Date.now() > end) throw new Error(`never happened: ${what}`); await wait(200); } };
fs.mkdirSync(shots, { recursive: true });
const shot = (name: string) => fs.writeFileSync(path.join(shots, `${name}.png`), execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1e9 }));
/** Where something with this text is on the screen now. */
const find = (text: string) => {
  try { adb('shell', 'rm', '-f', '/sdcard/ui.xml'); adb('shell', 'uiautomator', 'dump', '/sdcard/ui.xml'); } catch { return undefined; }
  let nodes: string[] = [];
  try { nodes = adb('shell', 'cat', '/sdcard/ui.xml').match(/<node [^>]*>/g) ?? []; } catch { return undefined; }
  // A slow emulator's own home screen may stop answering, and its dialog covers the app.
  const stuck = nodes.map((n) => n.match(/text="(.*) isn(?:'|&apos;|&#39;)t responding"/)?.[1]).find(Boolean);
  if (stuck === 'CCXT') throw new Error('the app stopped answering');
  if (stuck && text !== 'Close app') { const at = find('Close app'); if (at) adb('shell', 'input', 'tap', ...at); return undefined; }
  const box = nodes.filter((n) => n.includes(`"${text}"`)).pop()?.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)?.slice(1).map(Number);
  return box && [(box[0] + box[2]) / 2, (box[1] + box[3]) / 2].map((v) => String(Math.round(v)));
};
const see = async (text: string, ms = 40_000) => { let at: string[] | undefined; await until(() => (at = find(text)), `"${text}" on the screen`, ms); return at!; };
/** The page moves while the keyboard comes and goes, so this waits until the thing stands still. */
const tap = async (text: string) => {
  let last = await see(text);
  for (;;) { await wait(300); const now = await see(text); if (String(now) === String(last)) break; last = now; }
  adb('shell', 'input', 'tap', ...last);
};
const launch = () => adb('shell', 'am', 'start', '-W', '-n', `${id}/.Main`);

const model = await mockModel({ 'from the phone': [{ text: 'And this one too.' }], 'hello from the computer': [{ text: 'Hello. This answer appears on the computer and on the phone.' }] });
const events: [string, any][] = [];
const engine = new Engine(fs.mkdtempSync(path.join(os.tmpdir(), 'harness-android-')), {}, path.join(root, 'playbooks'), (e, p) => events.push([e, p]));
const asked: string[] = [];
let probed = '';
for (const [name, work] of Object.entries(engine.rpc) as [string, any][]) (engine.rpc as any)[name] = (args: any) => { asked.push(name); if (String(args?.id).startsWith('probe:')) probed = args.id.slice(6); return work(args); };
let failed = false;
try {
  engine.rpc.saveProvider({ provider: { id: 'm', name: 'Mock', kind: 'openai', baseUrl: model.url, model: 'scripted' } });
  const desk = (engine as any).desks[0];
  const panel = (engine as any).savePanel({ title: 'Probe', html: PROBE, sites: ['example.com', 'iroh.computer'] });
  engine.rpc.panelAccess({ mode: 'all' }); // on the computer only: a panel on a phone stays sealed
  Object.assign(desk, { widgets: [
    { id: 'a', kind: 'chart', props: { exchange: 'kraken', symbol: 'BTC/USD', timeframe: '15m' }, x: 0, y: 0, w: 8, h: 9 },
    { id: 'b', kind: 'panel', props: { id: panel.id }, x: 0, y: 9, w: 8, h: 6 },
    { id: 'c', kind: 'portfolio', props: {}, x: 8, y: 0, w: 4, h: 6 },
  ] });
  await engine.rpc.phonePair({});
  console.log('relay:', engine.remote.view().reachable ? 'reachable' : 'not reachable');
  try { adb('uninstall', id); } catch { /* it was not there */ }
  adb('install', apk);
  // Just started, an emulator is too busy to answer. Wait until its home screen can be read three times in a row.
  for (let calm = 0, end = Date.now() + 120_000; calm < 3 && Date.now() < end; await wait(1000)) calm = find('com.google.android.apps.nexuslauncher') ? calm + 1 : 0;
  launch();
  await until(() => {
    if (find('android.widget.EditText')) return true;
    const at = find('Paste the code instead');
    if (at) adb('shell', 'input', 'tap', ...at);
    return false;
  }, 'the field for the code');
  await tap('android.widget.EditText');
  // A slow emulator loses the end of a long text typed at once.
  const code = engine.remote.view().pairing!.text;
  for (const part of code.match(/.{1,16}/g)!) { adb('shell', 'input', 'text', part); await wait(300); }
  await see(code, 20_000);
  shot('1-pairing');
  await tap('Connect');
  await until(() => Object.keys(engine.remote.view().online).length, 'the phone connecting');
  console.log('ok    it pairs with the code');
  await until(() => asked.includes('subscribe'), 'the phone asking for live prices');
  console.log('ok    it shows the workspace and asks for live prices');
  await until(() => probed, 'the panel running');
  assert.deepEqual(JSON.parse(probed), NOTHING);
  console.log('ok    a panel runs, and cannot reach the network, the app around it or the phone');
  await engine.rpc.chat({ deskId: desk.id, text: 'hello from the computer' });
  await wait(6000);
  shot('2-desk');
  engine.rpc.removeWidget({ deskId: desk.id, id: 'a' }); // the tool that reads the screen needs one without live prices
  await wait(1500);
  // From here on one failure does not hide the next.
  const step = async (name: string, work: () => Promise<void>) => {
    try { await work(); console.log('ok   ', name); } catch (e) { failed = true; console.error('FAIL ', name, String(e)); try { find(''); console.error((adb('shell', 'cat', '/sdcard/ui.xml').match(/(text|content-desc)="[^"]+"/g) ?? []).join(' ')); shot(`failed-${name.replace(/\W+/g, '-').slice(0, 20)}`); } catch { /* the phone is gone */ } }
  };
  await step('the menu adds a workspace on the computer, and Back closes the menu and not the app', async () => {
    // The tool that reads the screen does not notice the open menu, so this goes by where the button is.
    const [width, height] = adb('shell', 'wm', 'size').match(/(\d+)x(\d+)/)!.slice(1).map(Number);
    await tap('Menu');
    await wait(1500);
    shot('3-menu');
    adb('shell', 'input', 'tap', String(Math.round(width * 0.39)), String(Math.round(height * 0.192)));
    await until(() => (engine as any).desks.length === 2, 'the new desk on the computer', 15_000);
    engine.rpc.removeDesk({ deskId: (engine as any).desks.find((d: any) => d !== desk).id });
    await wait(2000);
    await tap('Menu');
    await wait(1500);
    adb('shell', 'input', 'keyevent', 'BACK');
    await wait(3000);
    assert.ok(Object.keys(engine.remote.view().online).length, 'the app is still in front');
  });
  await step('the chat goes both ways', async () => {
    await tap('AI');
    await see('Hello. This answer appears on the computer and on the phone.');
    await tap('android.widget.EditText');
    for (const part of ['from', '%sthe', '%sphone']) { adb('shell', 'input', 'text', part); await wait(300); }
    await see('from the phone');
    shot('4-typing');
    await tap('Send');
    await until(() => desk.chat.some((m: any) => m.role === 'user' && m.text === 'from the phone'), 'the message reaching the computer');
  });
  await step('it comes back by itself, without a code', async () => {
    adb('shell', 'input', 'keyevent', 'HOME');
    await until(() => !Object.keys(engine.remote.view().online).length, 'the line ending with the app asleep');
    launch();
    await until(() => Object.keys(engine.remote.view().online).length, 'the phone coming back');
  });
  if (adb('shell', 'getprop', 'ro.kernel.qemu').trim() === '1') await step('after a restart it asks who you are, then connects', async () => {
    adb('shell', 'locksettings', 'set-pin', '1234');
    try {
      adb('shell', 'am', 'force-stop', id);
      launch();
      await see('Open your workspace');
      shot('5-locked');
      adb('shell', 'input', 'text', '1234');
      adb('shell', 'input', 'keyevent', 'ENTER');
      await see('Menu');
      await until(() => Object.keys(engine.remote.view().online).length, 'the phone after a restart');
    } finally { adb('shell', 'locksettings', 'clear', '--old', '1234'); }
  });
  engine.rpc.phoneRemove({ id: engine.settings.remote!.phones[0].id });
  await see('Scan the code');
  shot('6-removed');
  console.log('ok    a removed phone goes back to the start');
} catch (e) {
  failed = true;
  console.error(e);
  try { shot('failed'); find(''); console.error((adb('shell', 'cat', '/sdcard/ui.xml').match(/(text|content-desc|hint|class)="[^"]+"/g) ?? []).join(' ')); console.error(adb('logcat', '-d', '-t', '20000').split('\n').filter((l) => /CONSOLE|E AndroidRuntime|com\.ccxt|iroh/.test(l)).slice(-60).join('\n')); } catch { /* the phone is gone */ }
}
await engine.close();
model.close();
process.exit(failed ? 1 : 0);
