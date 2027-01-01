// Drives the desktop app and the phone app at the same time and records both. run.sh starts it: record.mts <changed copy of harness> <output folder>
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import http from 'node:http'; import { execFileSync, spawn } from 'node:child_process';
import { _electron } from 'playwright-core';
const [root, rec] = process.argv.slice(2).map((p) => path.resolve(p)), DEV = process.env.DEVICE ?? 'iPhone 17', id = 'com.ccxt.phone';
fs.rmSync(rec, { recursive: true, force: true }); fs.mkdirSync(path.join(rec, 'd'), { recursive: true });
const JS = path.join(rec, 'phone.js'), CAM = path.join(rec, 'cam.png'); const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const W = (kind: string, props: any, x: number, y: number, w: number, h: number) => ({ kind, props, x, y, w, h }); const m = { exchange: 'okx', symbol: 'BTC/USDT' };
const A: Record<string, any[]> = {
  'Set me up to trade Bitcoin': [{ calls: [{ name: 'layout_set', args: { mode: 'replace', widgets: [W('chart', { ...m, timeframe: '15m' }, 0, 0, 8, 8), W('ticket', m, 8, 0, 4, 9), W('orders', {}, 0, 8, 8, 5), W('book', m, 8, 9, 4, 8)] } }] }, { text: 'Your desk is ready: a live Bitcoin chart, an order ticket, your orders and the order book. It trades on paper money.' }],
  'what can I do from my phone': [{ text: 'You can see every workspace, talk to me and trade within your limits. Everything stays in step with this computer.' }] };
const server = http.createServer(async (q, r) => {
  if (q.url!.endsWith('/models')) return void r.setHeader('content-type', 'application/json').end('{"object":"list","data":[{"id":"demo","object":"model"}]}');
  let b = ''; for await (const c of q) b += c; const ms = JSON.parse(b).messages; const has = (x: any) => Object.keys(A).find((k) => JSON.stringify(x.content).includes(k));
  const at = ms.findLastIndex((x: any) => x.role === 'user' && has(x)); const st = A[at < 0 ? '' : has(ms[at])!]?.[ms.slice(at + 1).filter((x: any) => x.role === 'assistant').length] ?? { text: 'Done.' };
  r.setHeader('content-type', 'text/event-stream'); const send = (delta: any, f: string | null = null) => r.write(`data: ${JSON.stringify({ id: 'x', object: 'chat.completion.chunk', created: 1, model: 'demo', choices: [{ index: 0, delta, finish_reason: f }] })}\n\n`);
  await sleep(700); for (const w of (st.text ?? '').split(/(?<= )/)) if (w) { send({ role: 'assistant', content: w }); await sleep(75); }
  st.calls?.forEach((c: any, i: number) => send({ tool_calls: [{ index: i, id: `c${Date.now()}${i}`, type: 'function', function: { name: c.name, arguments: JSON.stringify(c.args) } }] }));
  send({}, st.calls ? 'tool_calls' : 'stop'); r.end('data: [DONE]\n\n'); });
await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
const app = await _electron.launch({ args: ['--use-mock-keychain', '--force-device-scale-factor=2', '--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding', root], cwd: root, env: { ...process.env, HARNESS_DATA: fs.mkdtempSync(path.join(os.tmpdir(), 'harness-demo-')) } as any });
const d = await app.firstWindow(); d.setDefaultTimeout(9000);
await app.evaluate(({ BrowserWindow }) => { const w = BrowserWindow.getAllWindows()[0]; w.setContentSize(1240, 776); w.webContents.setBackgroundThrottling(false); });
const call = (n: string, a?: unknown) => d.evaluate(([n, a]: any) => (window as any).harness.call(n, a), [n, a]); const snap = () => call('snapshot') as any;
await d.getByRole('button', { name: 'No, send nothing' }).click();
await call('saveProvider', { provider: { id: 'demo', name: 'Demo', kind: 'openai', baseUrl: `http://127.0.0.1:${(server.address() as any).port}/v1`, model: 'demo' }, secrets: { apiKey: 'none' } });
await d.getByRole('button', { name: 'Settings', exact: true }).click(); await d.locator('.settings nav').getByRole('button', { name: 'Phone' }).click(); await sleep(500);
const sim = (a: string[], e = {}) => execFileSync('xcrun', ['simctl', ...a], { env: { ...process.env, ...e } as any, stdio: 'ignore' });
try { sim(['uninstall', DEV, id]); } catch {} sim(['install', DEV, path.join(root, 'ios/build/Build/Products/Debug-iphonesimulator/CCXT.app')]);
sim(['launch', DEV, id], { SIMCTL_CHILD_DEMO_JS: JS, SIMCTL_CHILD_DEMO_CAM: CAM }); await sleep(4000);
const run = async (js: string) => { fs.writeFileSync(JS + '.t', js); fs.renameSync(JS + '.t', JS); while (fs.existsSync(JS)) await sleep(20); };
await run(`window.D={dot(el){const r=el.getBoundingClientRect(),o=document.createElement('div');o.style.cssText='position:fixed;z-index:9999;pointer-events:none;width:46px;height:46px;border-radius:50%;background:#ffffff66;border:2px solid #fffc;transition:opacity .45s,transform .45s;left:'+(r.left+r.width/2-25)+'px;top:'+(r.top+r.height/2-25)+'px';document.body.append(o);setTimeout(()=>{o.style.opacity=0;o.style.transform='scale(1.5)'},180);setTimeout(()=>o.remove(),800)},
 find(s,t){return [...document.querySelectorAll(s)].find(e=>e.offsetParent&&(!t||e.textContent.trim()===t||e.getAttribute('aria-label')===t))},tap(s,t){const e=D.find(s,t);D.dot(e);setTimeout(()=>e.click(),160)},
 set(e,v){Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value').set.call(e,v);e.dispatchEvent(new Event('input',{bubbles:true}))},type(s,v,ms){const e=D.find(s);D.dot(e);let i=0;const t=setInterval(()=>{D.set(e,v.slice(0,++i));if(i>=v.length)clearInterval(t)},ms)}}`);
const marks: [string, number][] = []; const mark = (n: string) => { marks.push([n, Date.now() / 1000]); console.log(n); };
// record both
const cdp = await d.context().newCDPSession(d); const frames: [string, number][] = []; let n = 0;
cdp.on('Page.screencastFrame', (f: any) => { const p = `d/${String(n++).padStart(5, '0')}.jpg`; fs.writeFileSync(path.join(rec, p), Buffer.from(f.data, 'base64')); frames.push([p, f.metadata.timestamp]); void cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }); });
await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 92, maxWidth: 2480, maxHeight: 1552 });
const v = spawn('xcrun', ['simctl', 'io', DEV, 'recordVideo', '--codec=h264', '--force', path.join(rec, 'phone.mp4')]); await new Promise<void>((r) => v.stderr.on('data', (x) => { if (/Recording started/.test(String(x))) { mark('phone-video'); r(); } }));
const dclick = async (l: any) => { const b = await l.boundingBox(); await d.evaluate(([x, y]: any) => { const o = document.createElement('div'); o.style.cssText = `position:fixed;z-index:9999;pointer-events:none;width:30px;height:30px;border-radius:50%;background:#ffffff55;border:2px solid #fffc;left:${x - 17}px;top:${y - 17}px;transition:opacity .4s,transform .4s`; document.body.append(o); setTimeout(() => { o.style.opacity = '0'; o.style.transform = 'scale(1.5)'; }, 180); setTimeout(() => o.remove(), 700); }, [b.x + b.width / 2, b.y + b.height / 2]); await sleep(160); await l.click(); };
let bad: any;
try {
  await sleep(1500); mark('code'); await dclick(d.getByRole('button', { name: 'Connect a phone' })); await d.locator('.qr svg').waitFor(); await sleep(1800);
  await d.screenshot({ path: CAM }); mark('scan'); await run(`D.tap('button','Scan the code')`);
  const end = Date.now() + 15000; while (!Object.keys((await snap()).phones.online).length) { if (Date.now() > end) throw new Error('not paired'); await sleep(50); } mark('paired');
  await sleep(2300); await dclick(d.locator('.settings nav').getByRole('button', { name: 'Close' })); await sleep(900);
  mark('ask'); await run(`D.type('textarea','Set me up to trade Bitcoin',55)`); await sleep(2100); await run(`D.tap('button','Send')`);
  await d.locator('.workspace .widget').nth(3).waitFor(); mark('desk'); await d.getByText('It trades on paper money').waitFor(); await sleep(1200); await run(`D.tap('.tabs button','Workspace')`); await sleep(4200);
  mark('reply'); await run(`D.tap('.tabs button','AI')`); await sleep(700); const box = d.getByRole('textbox', { name: 'Message' }); await dclick(box); await box.pressSequentially('what can I do from my phone?', { delay: 50 }); await sleep(300); await dclick(d.getByRole('button', { name: 'Send', exact: true })); await d.getByText('in step with this computer').waitFor(); await sleep(2200);
  mark('order'); await run(`D.tap('.tabs button','Workspace')`); await sleep(900); await run(`document.querySelector('.ticket').closest('.widget').scrollIntoView({behavior:'smooth',block:'start'})`); await sleep(1100); await run(`D.type('.ticket input','0.001',150)`); await sleep(1500); await run(`D.tap('.ticket button.primary')`);
  await d.locator('.widget', { hasText: 'Orders' }).getByText('BTC/USDT').first().waitFor(); mark('filled'); await sleep(4000);
} catch (e) { bad = e; console.error(e); await d.screenshot({ path: path.join(rec, 'failed.png') }); sim(['io', DEV, 'screenshot', path.join(rec, 'failed-phone.png')]); }
mark('end'); v.kill('SIGINT'); await new Promise((r) => v.on('close', r)); await cdp.send('Page.stopScreencast'); fs.writeFileSync(path.join(rec, 'marks.json'), JSON.stringify({ marks, frames }));
await app.close(); server.close(); process.exit(bad ? 1 : 0);
