import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { Engine } from '../src/engine/engine';
import { learn } from '../src/engine/redact';
import { forPhone, PHONE_CALLS } from '../src/engine/remote';
import { Link, type Computer, type LinkState } from '../src/phone/link';
import { pack, unpack } from '../src/shared/frames';
import { pairText, readPairText } from '../src/shared/remote';
import { mockModel, type Step } from './mock-model';
import { nodePipe } from './node-pipe';

process.env.HARNESS_REMOTE_LOCAL = '1'; // a real encrypted line, on this computer only

const cleanup: (() => unknown)[] = [];
after(async () => {
  await Promise.allSettled(cleanup.map((c) => c()));
  setTimeout(() => process.exit(), 200).unref();
});
const until = async <T>(look: () => T | undefined | false, what: string, ms = 8000) => { const end = Date.now() + ms; while (Date.now() < end) { const v = look(); if (v) return v; await new Promise((r) => setTimeout(r, 10)); } throw new Error(`never happened: ${what}`); };

function computer(dir = fs.mkdtempSync(path.join(os.tmpdir(), 'harness-remote-')), secrets: any = {}) {
  const events: [string, any][] = [];
  const engine = new Engine(dir, secrets, path.join(import.meta.dirname, '../playbooks'), (e, p) => { events.push([e, p]); if (e === 'vault' && (p as any).name === 'remote') secrets.remote = (p as any).values; });
  let closed = false;
  const close = async () => { if (!closed) { closed = true; await engine.close(); } };
  cleanup.push(close);
  return { engine, events, dir, secrets, close, code: async () => { await engine.rpc.phonePair({}); return engine.remote.view().pairing!.text; } };
}

async function phone(key?: Uint8Array, name = "Pablo's iPhone") {
  const pipe = await nodePipe(key);
  cleanup.push(() => pipe.quit());
  const events: [string, any][] = [];
  const states: LinkState[] = [];
  let saved: Computer | undefined;
  const link = new Link({ pipe, name, load: () => saved, save: (c) => { saved = c; }, event: (e, p) => events.push([e, p]), changed: (s) => states.push(s) });
  cleanup.push(() => link.forget());
  return { link, pipe, events, states, saved: () => saved };
}

test('messages survive packing, and a small one cannot unpack into a huge one', async () => {
  const source = (b: Buffer) => { let at = 0; return { readExact: async (n: number) => { if (at + n > b.length) throw new Error('end'); return b.subarray(at, (at += n)); } }; };
  for (const text of ['', '{}', JSON.stringify({ a: 'é€😀'.repeat(900) })]) assert.equal(await unpack(source(pack(text)), 1e6), text);
  await assert.rejects(unpack(source(pack('x'.repeat(5000))), 1000));
  await assert.rejects(unpack(source(Buffer.from([255, 255, 255, 255, 0])), 1000), /too large/);
});
test('only our own codes are read', () => {
  const ticket = 'endpoint' + 'a2'.repeat(30);
  assert.deepEqual(readPairText(` ${pairText(ticket, 'ab'.repeat(16))}\n`), { ticket, code: 'ab'.repeat(16) });
  assert.throws(() => readPairText('https://example.com'), /not a code/);
  assert.throws(() => readPairText(`ccxt-app:9:${ticket}:${'ab'.repeat(16)}`), /different versions/);
});

test('a phone pairs once with the code, and comes back without it', async () => {
  const c = computer();
  assert.equal(c.engine.remote.view().status, 'off', 'nothing listens before the first pairing');
  const text = await c.code();
  const p = await phone();
  await p.link.pair(text);
  assert.equal(p.link.state.phase, 'online');
  assert.equal(c.engine.settings.remote!.phones[0].name, "Pablo's iPhone");
  assert.equal(c.engine.remote.view().pairing, undefined, 'the code is gone after one use');
  assert.ok(c.events.some(([e, x]) => e === 'notice' && /is now connected/.test(x.title)));
  assert.ok(c.events.some(([e, x]) => e === 'awake' && x === true));

  const thief = await phone(undefined, 'Thief');
  await assert.rejects(thief.link.pair(text));
  assert.equal(c.engine.settings.remote!.phones.length, 1);

  p.pipe.close();
  await until(() => !Object.keys(c.engine.remote.view().online).length, 'the computer noticing');
  p.link.state = { ...p.link.state, phase: 'offline' };
  p.link.wake();
  await until(() => p.link.state.phase === 'online', 'coming back');
});
test('a stranger is turned away, also while another phone is pairing, and wrong codes run out', async () => {
  const c = computer();
  const text = await c.code();
  const { ticket } = readPairText(text);
  const p = await phone();
  for (let i = 0; i < 4; i++) await assert.rejects(p.link.pair(pairText(ticket, 'ab'.repeat(16))), /already used or is too old/);
  assert.ok(c.engine.remote.view().pairing);
  await assert.rejects(p.link.pair(pairText(ticket, 'ab'.repeat(16))));
  assert.equal(c.engine.remote.view().pairing, undefined, 'five wrong codes end the pairing');
  await assert.rejects(p.link.pair(text), /connected to that computer|already used|Could not reach/); // it stops listening a moment later
  assert.equal(c.engine.settings.remote?.phones.length ?? 0, 0);

  // Without a hello, or with one that brings no code, there is no way to a call.
  await c.engine.rpc.phonePair({});
  const raw = await nodePipe();
  cleanup.push(() => raw.quit());
  const heard: string[] = [];
  let why = '';
  raw.onText((t) => heard.push(t));
  raw.onClosed((w) => { why = w; });
  await raw.connect(readPairText(c.engine.remote.view().pairing!.text).ticket);
  await raw.raw(JSON.stringify({ id: 1, method: 'snapshot' }));
  await until(() => why, 'being turned away');
  await raw.connect(readPairText(c.engine.remote.view().pairing!.text).ticket);
  why = '';
  await raw.raw(JSON.stringify({ hello: { protocol: 1, name: 'x' } }));
  await until(() => why === 'unknown', 'being turned away');
  assert.deepEqual(heard, []);
});
test('a phone sees no secrets and cannot touch keys, limits, connectors or other phones', async () => {
  const secret = 'sk-very-secret-key-1234';
  const c = computer(undefined, { 'account:x': { apiKey: secret } });
  learn({ secret });
  c.engine.settings.mcp = [{ id: 'm', name: 'News', url: `https://a.b/?key=${secret}` }] as any;
  c.engine.settings.proxies = [{ id: 'px', name: 'Office', url: 'http://proxy.example:8080', user: 'proxy-user' }];
  c.engine.settings.exchangeProxy = 'px';
  Object.assign(c.engine.settings, { heartbeat: { minutes: 60, from: '08:00', to: '22:00' }, guard: { on: true, pct: 3 }, feeds: ['a/b'], panelAccess: { mode: 'all', sites: ['a-site.example'] } });
  c.engine.rpc.saveMemory({ kind: 'you', text: 'lives-in-a-private-place' });
  c.engine.settings.providers = [{ id: 'p', name: 'P', kind: 'openai', baseUrl: 'https://private.example/v1', model: 'm' }];
  const p = await phone();
  await p.link.pair(await c.code());
  const all = JSON.stringify(await p.link.call('snapshot'));
  const picture: any = await p.link.call('snapshot');
  assert.deepEqual([picture.hooks, picture.settings.heartbeat, picture.settings.guard, picture.settings.feeds, picture.settings.panelAccess, picture.custom], [[], undefined, undefined, undefined, undefined, undefined]);
  for (const hidden of [secret, 'lives-in-a-private-place', 'proxy.example', 'proxy-user', 'private.example', c.secrets.remote.key, p.pipe.id]) assert.ok(!all.includes(hidden), hidden);
  const closed = Object.keys(c.engine.rpc).filter((m) => !PHONE_CALLS.has(m));
  for (const m of ['saveAccount', 'removeAccount', 'saveProvider', 'saveMcp', 'saveTelegram', 'removeTelegram', 'phonePair', 'phoneRemove', 'saveWakes', 'saveMemory', 'decideMemory', 'saveHeartbeat', 'saveGuard', 'switchHook', 'deleteHook', 'journalRead', 'strategyStress', 'panelAccess', 'saveProxy', 'checkKey', 'listModels', 'chatgptStart', 'recordingDelete', 'chooseCustom', 'saveKeys', 'share', 'readShared', 'takeShared', 'screen', 'looked', 'restartLossCount', 'saveRunning']) assert.ok(closed.includes(m), m);
  for (const m of [...closed, 'constructor', '__proto__', 'toString']) await assert.rejects(p.link.call(m, {}), /only be changed on the computer/, m);
  for (const m of PHONE_CALLS) assert.ok(Object.hasOwn(c.engine.rpc, m), `${m} does not exist`);
  c.engine.rpc.saveWakes({ value: 5 });
  const [, settings] = await until(() => p.events.find(([e, x]) => e === 'settings' && x.maxWakesPerHour === 5), 'the change');
  c.engine.rpc.saveMemory({ kind: 'you', text: 'a-later-private-note' });
  await new Promise((r) => setTimeout(r, 1200));
  for (const hidden of [secret, 'private-place', 'a-later-private-note']) assert.ok(!JSON.stringify(p.events).includes(hidden), hidden);
  assert.ok(!settings.remote);
  assert.deepEqual(forPhone('mcp', [{ id: 'm', name: 'n', url: 'u', command: 'c', args: ['a'] }]), [{ id: 'm', name: 'n' }]);
});

test('the AI talks on both at once, whoever asked', async () => {
  const script: Record<string, Step[]> = { 'from the phone': [{ text: 'Answer to the phone.' }], 'from the desktop': [{ text: 'Answer to the desktop.' }] };
  const model = await mockModel(script);
  cleanup.push(() => model.close());
  const c = computer();
  c.engine.rpc.saveProvider({ provider: { id: 'm', name: 'm', kind: 'openai', baseUrl: model.url, model: 'scripted' } });
  const p = await phone();
  await p.link.pair(await c.code());
  const { desks } = await p.link.call('snapshot');
  const deskId = desks[0].id;
  await p.link.call('chat', { deskId, text: 'from the phone' });
  c.engine.rpc.chat({ deskId, text: 'from the desktop' });
  const chat = (list: [string, any][]) => list.filter(([e]) => e === 'chat').map(([, x]) => `${x.item.role}: ${x.item.text}`);
  await until(() => chat(p.events).some((t) => /to the desktop/.test(t)) && chat(p.events).some((t) => /to the phone/.test(t)), 'both answers');
  await until(() => p.events.filter(([e]) => e === 'delta').length === c.events.filter(([e]) => e === 'delta').length, 'every word');
  assert.deepEqual(p.events.filter(([e]) => e === 'chat' || e === 'delta'), JSON.parse(JSON.stringify(c.events.filter(([e]) => e === 'chat' || e === 'delta'))), 'the same words in the same order');
  // Changes to the desk travel both ways too.
  await p.link.call('renameDesk', { deskId, name: 'Named on the phone' });
  await until(() => c.events.some(([e, x]) => e === 'desks' && x[0].name === 'Named on the phone'), 'the desktop hearing it');
  c.engine.rpc.addDesk({});
  await until(() => p.events.some(([e, x]) => e === 'desks' && x.length === 2), 'the phone hearing it');
});
test('live prices reach a phone only while it looks at them, and stop with it', async () => {
  const c = computer();
  let push = (_: unknown) => {};
  let stopped = 0;
  Object.assign(c.engine.markets, { listen: (_: unknown, cb: any) => { push = cb; return () => { stopped++; }; }, read: async () => 1 });
  const p = await phone();
  await p.link.pair(await c.code());
  const topic = 'ticker|okx|BTC/USDT';
  await p.link.call('subscribe', { topic });
  await p.link.call('subscribe', { topic }); // asked twice, counted once
  push({ last: 42 });
  await until(() => p.events.some(([e, x]) => e === 'data' && x.topic === topic && x.value.last === 42), 'a price');
  await p.link.call('unsubscribe', { topic });
  assert.equal(stopped, 1);
  await p.link.call('subscribe', { topic });
  p.pipe.close();
  await until(() => stopped === 2, 'the stream ending with the phone');
});
test('an approval can be answered on the phone, and says so', async () => {
  const c = computer();
  const p = await phone();
  await p.link.pair(await c.code());
  const answer = (c.engine as any).approve({ kind: 'order', title: 'Buy', lines: [] }) as Promise<boolean>;
  const [, [a]] = await until(() => p.events.find(([e, x]) => e === 'approvals' && x.length), 'the question');
  assert.equal(await p.link.call('decide', { id: a.id, ok: true }), true);
  assert.equal(await answer, true);
  assert.equal(await p.link.call('decide', { id: a.id, ok: true }), false, 'a second tap does nothing');
});
test('a removed phone is cut off at once and told so', async () => {
  const c = computer();
  const p = await phone();
  await p.link.pair(await c.code());
  await until(() => c.engine.remote.view().online[p.pipe.id], 'online');
  c.engine.rpc.phoneRemove({ id: p.pipe.id });
  await until(() => p.link.state.phase === 'unpaired', 'the phone knowing');
  assert.match(p.link.state.problem!, /not connected to that computer any more/);
  assert.equal(p.saved(), undefined);
  await assert.rejects(p.link.call('halt'), /not connected/);
  await until(() => c.engine.remote.view().status === 'off', 'nothing listening any more');
});
test('a phone unused for a month has to pair again', async () => {
  const c = computer();
  const p = await phone();
  await p.link.pair(await c.code());
  p.link.sleep();
  p.pipe.close();
  await until(() => !Object.keys(c.engine.remote.view().online).length, 'gone');
  c.engine.settings.remote!.phones[0].lastSeen = Date.now() - 31 * 86_400_000;
  p.link.state = { ...p.link.state, phase: 'offline' };
  p.link.wake();
  await until(() => p.link.state.phase === 'unpaired', 'being forgotten');
  assert.equal(c.engine.settings.remote!.phones.length, 0);
});
test('when the computer goes away, open calls fail and are not sent again', async () => {
  const c = computer();
  let orders = 0;
  c.engine.rpc.order = () => { orders++; return new Promise(() => {}); };
  const p = await phone();
  await p.link.pair(await c.code());
  const order = p.link.call('order', { intent: {} });
  await until(() => orders === 1, 'the order arriving');
  const lost = assert.rejects(order, /Check whether this went through/);
  await c.close();
  await lost;
  await assert.rejects(p.link.call('order', { intent: {} }), /nothing was sent/);
  // The computer comes back with the same key, and the phone finds it.
  const again = computer(c.dir, c.secrets);
  again.engine.rpc.order = () => { orders++; };
  const text = await again.code();
  p.link.state = { ...p.link.state, computer: { ...p.link.state.computer!, ticket: readPairText(text).ticket } }; // without discovery, the new port has to be told
  await until(() => p.link.state.phase === 'online', 'finding it again', 15_000);
  assert.equal(orders, 1);
});
test('a phone on a slow line gets the newest price, not every price', async () => {
  const c = computer();
  let push = (_: unknown) => {};
  Object.assign(c.engine.markets, { listen: (_: unknown, cb: any) => { push = cb; return () => {}; }, read: async () => 0 });
  const p = await phone();
  await p.link.pair(await c.code());
  await p.link.call('subscribe', { topic: 'ticker|okx|BTC/USDT' });
  const big = 'x'.repeat(20_000);
  for (let i = 1; i <= 3000; i++) c.engine.remote.event('data', { topic: 'ticker|okx|BTC/USDT', value: { i, big } });
  void push;
  await until(() => p.events.some(([e, x]) => e === 'data' && x.value.i === 3000), 'the newest');
  assert.ok(p.events.filter(([e]) => e === 'data').length < 100);
});
