// The real desktop app and the phone's interface next to each other, over a real encrypted line on this computer.
// A browser window of an iPhone's size stands in for the iPhone app; test/node-pipe.ts for its Swift part.
// Run with: npm run test:phone (on a Linux server: xvfb-run -a npm run test:phone). SHOTS=<folder> keeps pictures.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { _electron, chromium } from 'playwright-core';
import { mockModel } from './mock-model';
import { nodePipe } from './node-pipe';

const shots = process.env.SHOTS;
const root = path.join(import.meta.dirname, '..');
const model = await mockModel({
  'build me a desk': [
    { calls: [{ name: 'layout_set', args: { mode: 'replace', widgets: [
      { kind: 'chart', props: { exchange: 'okx', symbol: 'BTC/USDT', timeframe: '15m' }, x: 0, y: 0, w: 8, h: 9 },
      { kind: 'book', props: { exchange: 'okx', symbol: 'BTC/USDT' }, x: 8, y: 0, w: 4, h: 9 },
      { kind: 'arbitrage', props: { symbols: ['BTC/USDT', 'ETH/USDT', 'SOL/USDT'], exchanges: ['okx', 'kucoin'], sizeUsd: 1000 }, x: 0, y: 9, w: 8, h: 6 },
      { kind: 'portfolio', x: 8, y: 9, w: 4, h: 6 },
      { kind: 'ticket', props: { exchange: 'okx', symbol: 'BTC/USDT' }, x: 0, y: 15, w: 4, h: 9 },
      { kind: 'orders', x: 4, y: 15, w: 8, h: 6 },
      { kind: 'panel', props: { id: 'panel-test' }, x: 0, y: 24, w: 6, h: 6 },
    ] } }] },
    { text: 'Your desk is ready. **BTC** is on the chart, with the order book, prices across two exchanges and your paper accounts.' },
  ],
  'spend more': [
    { calls: [{ name: 'limits_open', args: { account: 'Paper OKX', limit: 'maxOrderUsd', needed: '$90000 per order', reason: 'You asked for a larger order than this account allows.' } }] },
    { text: 'The limits stay as they were.' },
  ],
  'what do you see': [{ text: 'A quiet market. The spread on OKX is a fraction of a basis point.' }],
});

const data = fs.mkdtempSync(path.join(os.tmpdir(), 'harness-phone-'));
fs.mkdirSync(path.join(data, 'desk/panels'), { recursive: true });
fs.writeFileSync(path.join(data, 'desk/panels/panel-test.json'), JSON.stringify({ id: 'panel-test', title: 'Live stream', version: 1, sites: ['video.example'], html: '<p>Stream</p><iframe src="https://video.example/live"></iframe>' }));
const app = await _electron.launch({ executablePath: process.env.APP, args: [...(process.getuid?.() === 0 ? ['--no-sandbox'] : []), ...(process.platform === 'linux' ? ['--password-store=basic'] : ['--use-mock-keychain']), '--force-device-scale-factor=2', ...(process.env.APP ? [] : [root])], cwd: root, env: { ...process.env, HARNESS_DATA: data, HARNESS_REMOTE_LOCAL: '1' } as any });
const desktop = await app.firstWindow();
const pipe = await nodePipe();
const browser = await chromium.launch(fs.existsSync('/opt/pw-browsers/chromium') ? { executablePath: '/opt/pw-browsers/chromium' } : { channel: 'chrome' });
const phone = await (await browser.newContext({ viewport: { width: 393, height: 852 }, deviceScaleFactor: 2, hasTouch: true, isMobile: true })).newPage();
const problems: string[] = [];
for (const [name, page] of [['desktop', desktop], ['phone', phone]] as const) {
  page.on('pageerror', (e) => problems.push(`${name}: ${e}`));
  page.on('console', (m) => m.type() === 'error' && !/video\.example/.test(m.text()) && problems.push(`${name}: ${m.text()}`));
}
let scanned = '';
let asked = 0;
let panels: Record<string, string> = {};
await phone.exposeFunction('__native', async (m: any) => {
  if (m.op === 'connect') return pipe.connect(m.ticket);
  if (m.op === 'send') return pipe.send(m.text);
  if (m.op === 'close') return pipe.close();
  if (m.op === 'panels') return void (panels = m.panels);
  if (m.op === 'scan') return scanned;
  if (m.op === 'confirm') return ++asked > 0;
});
pipe.onText((text) => void phone.evaluate((t) => (window as any).phoneNative.text(t), text).catch(() => {}));
pipe.onClosed((why) => void phone.evaluate((w) => (window as any).phoneNative.closed(w), why).catch(() => {}));
await phone.addInitScript('globalThis.__name = (f) => f'); // tsx wraps functions with it
await phone.addInitScript(() => {
  (window as any).phoneStart = { name: 'Test iPhone', panels: 'http://panel.test/' };
  (window as any).webkit = { messageHandlers: { native: { postMessage: (m: unknown) => (window as any).__native(m) } } };
});
await phone.route('http://phone.test/**', (route) => route.fulfill(route.request().url().endsWith('/start.js') ? { body: '', contentType: 'text/javascript' } : { path: path.join(root, 'dist/ui', new URL(route.request().url()).pathname) }));

await phone.route('http://panel.test/**', (route) => route.fulfill({ body: panels[new URL(route.request().url()).pathname.slice(1)] ?? '', contentType: 'text/html' }));

const shot = async (name: string) => {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await Promise.all([phone.screenshot({ path: path.join(shots, `${name}-phone.png`) }), desktop.screenshot({ path: path.join(shots, `${name}-desktop.png`) })]);
};
const step = async (name: string, work: () => Promise<unknown>) => {
  const t = Date.now();
  try {
    const note = await work();
    console.log(`ok    ${name} (${Date.now() - t} ms)${note ? `: ${note}` : ''}`);
  } catch (e: any) {
    console.log(`FAIL  ${name}: ${e.message}`);
    await shot(`failed-${name.replace(/\W+/g, '-')}`);
    if (problems.length) console.log('Problems:\n' + problems.join('\n'));
    process.exit(1); // the steps build on each other
  }
};
const call = (method: string, args?: unknown) => desktop.evaluate(([m, a]: any) => (window as any).harness.call(m, a), [method, args]);
const until = async (ready: () => Promise<unknown>, what: string) => {
  for (let i = 0; i < 100; i++, await new Promise((r) => setTimeout(r, 200))) if (await ready()) return;
  throw new Error(`never happened: ${what}`);
};
desktop.setDefaultTimeout(15_000);
phone.setDefaultTimeout(15_000);

await step('the phone starts by asking for a code', async () => {
  await phone.goto('http://phone.test/phone.html');
  await phone.getByRole('button', { name: 'Scan the code' }).waitFor();
});
await step('one scan connects it', async () => {
  await desktop.getByRole('button', { name: 'No, send nothing' }).click();
  await desktop.getByRole('button', { name: 'Settings', exact: true }).click();
  await call('saveProvider', { provider: { id: 'mock', name: 'Mock', kind: 'openai', baseUrl: model.url, model: 'scripted' }, secrets: { apiKey: 'none-needed' } });
  await desktop.locator('.settings nav').getByRole('button', { name: 'Phone' }).click();
  await desktop.getByRole('button', { name: 'Connect a phone' }).click();
  await desktop.locator('.qr svg').waitFor();
  await shot('1-pairing');
  scanned = (await call('snapshot') as any).phones.pairing.text;
  await phone.getByRole('button', { name: 'Scan the code' }).click();
  await phone.getByRole('heading', { name: 'What should this workspace do?' }).waitFor();
  await desktop.locator('.item', { hasText: 'Test iPhone' }).getByText('Connected directly').waitFor();
  await desktop.locator('.settings nav').getByRole('button', { name: 'Close' }).click();
});
await step('a request typed on the phone builds the workspace on both', async () => {
  await phone.getByRole('textbox', { name: 'Message' }).fill('build me a desk');
  await phone.getByRole('button', { name: 'Send', exact: true }).click();
  await desktop.locator('.workspace .widget').nth(5).waitFor();
  await phone.locator('.stacked .widget').nth(5).waitFor();
  assert.equal(await phone.locator('.widget h3').allInnerTexts().then((t) => t.sort().join()), await desktop.locator('.widget h3').allInnerTexts().then((t) => t.sort().join()));
  await desktop.getByText('Your desk is ready.').waitFor();
});
await step('live prices arrive on the phone', async () => {
  await phone.locator('.book .level').first().waitFor({ timeout: 25_000 });
  await phone.waitForTimeout(3000);
  await shot('2-desk');
  await phone.locator('.stacked').evaluate((el) => el.scrollTo(0, 780));
  await phone.waitForTimeout(400);
  await shot('3-desk-lower');
  await phone.locator('.stacked').evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await phone.waitForTimeout(400);
  await shot('4-desk-end');
});
await step('a question typed on the desktop is answered on both', async () => {
  await desktop.getByRole('textbox', { name: 'Message' }).fill('what do you see');
  await desktop.getByRole('button', { name: 'Send', exact: true }).click();
  await phone.locator('.tabs').getByRole('button', { name: 'AI' }).click();
  for (const page of [phone, desktop]) {
    await page.locator('.msg.user', { hasText: 'what do you see' }).waitFor();
    await page.getByText('A quiet market.').waitFor();
  }
  await shot('5-chat');
});
await step('a paper order from the phone shows on the desktop', async () => {
  await phone.locator('.tabs').getByRole('button', { name: 'Workspace' }).click();
  await phone.locator('.ticket input').first().fill('0.001');
  await phone.locator('.ticket button.primary').click();
  await phone.locator('.ticket').getByText(/Filled at/).waitFor();
  await desktop.locator('.widget', { hasText: 'Orders' }).getByText('BTC/USDT').first().waitFor();
  assert.equal(asked, 0, 'paper money needs no Face ID');
});
await step('a panel with a website says where that shows, and does not ask the AI to fix it', async () => {
  const widget = phone.locator('.widget', { has: phone.locator('iframe') });
  await widget.scrollIntoViewIfNeeded();
  await widget.getByText('shows only on the computer').waitFor();
  await widget.locator('iframe').contentFrame().getByText('Stream').waitFor();
  assert.equal(await widget.getByRole('button', { name: 'Ask the AI to fix it' }).count(), 0);
  await desktop.locator('.widget', { has: desktop.locator('iframe') }).getByRole('button', { name: 'Ask the AI to fix it' }).waitFor();
  await shot('4-panel');
});
await step('the AI asks about limits: the phone says where they are changed, and can say no', async () => {
  await phone.locator('.tabs').getByRole('button', { name: 'AI' }).click();
  await phone.getByRole('textbox', { name: 'Message' }).fill('spend more');
  await phone.getByRole('button', { name: 'Send', exact: true }).click();
  const [there, here] = [desktop, phone].map((p) => p.getByRole('dialog', { name: 'Limits of Paper OKX' }));
  await there.getByRole('button', { name: 'Save limits' }).waitFor();
  await here.getByText('can only be changed on your computer').waitFor();
  assert.equal(await here.locator('input').count(), 0);
  await phone.waitForTimeout(800);
  await shot('5-limits');
  await here.getByRole('button', { name: 'Leave them as they are' }).click();
  await there.waitFor({ state: 'detached' });
  await phone.getByText('The limits stay as they were.').waitFor();
  await phone.locator('.tabs').getByRole('button', { name: 'Workspace' }).click();
});
await step('a reached total-loss stop stays in sight on the phone until the computer lifts it', async () => {
  const account = async () => (await call('snapshot') as any).settings.accounts.find((a: any) => a.name === 'Paper OKX');
  const a = await account();
  await call('saveAccount', { account: { ...a, limits: { ...a.limits, totalLossUsd: 0.01 } } });
  await until(async () => (await account()).limits.lossCount, 'the count');
  // Selling back what was bought costs a fee, which is more than the cent.
  await phone.locator('.ticket').getByRole('button', { name: 'Sell', exact: true }).click();
  await phone.locator('.ticket input').first().fill('0.0009');
  await phone.locator('.ticket button.primary').click();
  await phone.getByText('Total-loss stop reached: Paper OKX. Everything was closed.').waitFor({ timeout: 60_000 });
  await shot('5-stopped');
  await call('restartLossCount', { id: a.id });
  await phone.locator('.link-banner').waitFor({ state: 'detached' });
  await call('saveAccount', { account: { ...a, limits: { ...a.limits, totalLossUsd: 0 } } });
});
await step('on its side, the phone has the columns of the desktop, and room for a word about the line', async () => {
  await phone.setViewportSize({ width: 915, height: 412 });
  await phone.locator('.top').getByRole('button', { name: 'Settings', exact: true }).waitFor();
  await phone.waitForTimeout(400);
  await shot('5-wide');
  const bottom = await phone.locator('.stage').evaluate((el) => [el.getBoundingClientRect().bottom, innerHeight]);
  assert.ok(Math.abs(bottom[0] - bottom[1]) < 2, `the desk fills the screen: ${bottom}`);
  const cut = await phone.locator('.workspace').evaluate((el) => [...el.querySelectorAll('.widget')].map((w) => w.getBoundingClientRect().right - el.getBoundingClientRect().right).filter((x) => x > 1));
  assert.deepEqual(cut, [], 'the windows fit next to the chat');
  const rows = await phone.evaluate(() => {
    const word = Object.assign(document.createElement('div'), { className: 'link-banner', textContent: 'Connecting' });
    document.querySelector('.top')!.after(word);
    const [w, stage] = [word, document.querySelector('.stage')!].map((el) => el.getBoundingClientRect());
    word.remove();
    return { word: w.height, gap: stage.top - w.bottom, below: innerHeight - stage.bottom };
  });
  assert.ok(rows.word < 50 && rows.gap < 3 && rows.below < 2, JSON.stringify(rows));
  await phone.setViewportSize({ width: 393, height: 852 });
  await phone.getByRole('button', { name: 'Menu' }).waitFor();
});
await step('nothing on the phone is wider than its screen', async () => {
  const wide = await phone.evaluate(() => [...document.querySelectorAll('body *')].filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.right > innerWidth + 1 && !el.closest('.rail, .scroll-x, .body, .segments, .chart-area, table, nav'); }).slice(0, 5).map((el) => `${el.tagName}.${el.className}`));
  assert.deepEqual(wide, []);
});
await step('the journal, from the menu', async () => {
  await phone.getByRole('button', { name: 'Menu' }).click();
  await phone.getByRole('button', { name: 'Journal' }).click();
  await phone.locator('dialog .journal').getByText('locked in, after fees and funding').waitFor();
  await phone.waitForTimeout(300);
  await shot('5-journal');
  const over = await phone.locator('dialog').evaluate((d) => d.getBoundingClientRect().right - innerWidth);
  assert.ok(over <= 0, 'the journal fits the screen');
  await phone.getByRole('button', { name: 'Close', exact: true }).click();
  await phone.locator('dialog').waitFor({ state: 'detached' });
});
await step('the list of workspaces, settings and halting', async () => {
  await phone.getByRole('button', { name: 'Menu' }).click();
  await phone.locator('.rail .pick').first().waitFor();
  await phone.waitForTimeout(300);
  await shot('6-desks');
  await phone.getByRole('button', { name: 'Settings', exact: true }).click();
  await phone.getByText('can only be changed on the computer').waitFor();
  await shot('7-settings');
  await phone.locator('.settings nav').getByRole('button', { name: 'Close' }).click();
  await phone.getByRole('button', { name: 'Halt trading' }).click();
  await shot('8-halt-asked');
  assert.equal((await call('snapshot') as any).settings.halted, undefined, 'one touch does not halt');
  await phone.getByRole('button', { name: 'Tap again to halt' }).click();
  await desktop.getByRole('button', { name: /Trading is halted/ }).waitFor();
  await phone.getByRole('button', { name: /Trading is halted/ }).waitFor();
  await shot('9-halted');
  await desktop.getByRole('button', { name: /Trading is halted/ }).click();
  await phone.getByRole('button', { name: 'Halt trading' }).waitFor();
});
await step('the computer says next to the phones that it may fall asleep, and can be told to stay awake', async () => {
  const awake = () => app.evaluate(({ powerSaveBlocker }) => [0, 1, 2, 3].some((i) => powerSaveBlocker.isStarted(i)));
  assert.equal(await awake(), true);
  await call('saveRunning', { awake: false });
  await desktop.getByRole('button', { name: 'Settings', exact: true }).click();
  await desktop.locator('.settings nav').getByRole('button', { name: 'Phone' }).click();
  await desktop.getByText('This computer may fall asleep').waitFor();
  assert.equal(await awake(), false, 'off is off, also with a phone connected');
  await shot('9-sleep');
  await desktop.getByRole('button', { name: 'Keep it awake' }).click();
  await desktop.getByText('This computer may fall asleep').waitFor({ state: 'detached' });
  assert.equal(await awake(), true);
  await desktop.locator('.settings nav').getByRole('button', { name: 'Close' }).click();
});
await step('a removed phone goes back to the start', async () => {
  await call('phoneRemove', { id: pipe.id });
  await phone.getByText('not connected to that computer any more').waitFor();
  await shot('10-removed');
});
if (problems.length) { console.log('Problems:\n' + problems.join('\n')); process.exitCode = 1; }
await browser.close();
await app.close();
await pipe.quit();
model.close();
process.exit();
