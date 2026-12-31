import type { BiStream, Connection, Endpoint } from '@number0/iroh';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import os from 'node:os';
import { pack, unpack } from '../shared/frames';
import { version } from '../shared/release';
import { ALPN, MAX_FRAME, MAX_HELLO, PING_MS, PROTOCOL, SILENT_MS, pairText, type FromPhone, type Goodbye, type PairedPhone, type PhonesView, type RemoteSettings, type ToPhone } from '../shared/remote';
import type { Settings, Snapshot } from '../shared/types';
import { redact } from './redact';

const PAIR_MS = 5 * 60_000;
const MAX_TRIES = 5;
const FORGET_MS = 30 * 24 * 3_600_000;
const HELLO_MS = 10_000;
const MAX_PHONES = 10;
const MAX_STRANGERS = 5;
const MAX_WAITING = 60_000_000;

/**
 * Everything a phone may do. It sees and works the desks, but keys, limits, AI providers, connectors, recordings on
 * disk and the list of phones stay with whoever sits at the computer. A new call is closed to phones until it is added here.
 */
export const PHONE_CALLS = new Set([
  'snapshot', 'subscribe', 'unsubscribe', 'compare', 'arbitrage', 'funding', 'feed', 'metricHistory', 'journal', 'marketSearch', 'olderCandles', 'timeframes', 'support',
  'chat', 'stopAgent', 'addDesk', 'renameDesk', 'removeDesk', 'moveWidgets', 'removeWidget', 'useProvider', 'clearLook',
  'decide', 'limitsDone', 'order', 'cancelOrder', 'strategyStart', 'strategyStop', 'removeWatch', 'halt', 'resume',
  'setChart', 'chartView', 'saveDrawing', 'removeDrawing', 'clearDrawings', 'chartAlert',
]);

/** Everything a phone hears about. */
const PHONE_EVENTS = new Set(['chat', 'delta', 'desks', 'approvals', 'limitsAsk', 'notice', 'equity', 'accounts', 'orders', 'strategies', 'watches', 'news', 'mcp', 'settings', 'panels', 'recordings']);

/**
 * What a phone gets of a payload. Addresses and commands of connectors and proxies can hold keys, and the phone does not need them.
 * Settings are named one by one, so that a new one stays on the computer until somebody decides otherwise.
 */
export function forPhone(name: string, value: any): unknown {
  if (name === 'settings') {
    const { accounts, providers, activeProvider, maxWakesPerHour, look, recordingLimitGb, halted }: Settings = value;
    return {
      accounts: accounts.map(({ proxy, ...a }) => a), providers: providers.map(({ id, name, kind, model }) => ({ id, name, kind, model })), mcp: [],
      activeProvider, maxWakesPerHour, look, recordingLimitGb, halted,
    };
  }
  if (name === 'mcp') return value.map(({ url, command, args, ...m }: any) => m);
  return value;
}

export interface RemoteHooks {
  settings(): RemoteSettings | undefined;
  save(next: RemoteSettings): void;
  key(): string | undefined;
  saveKey(hex: string): void;
  snapshot(): Snapshot;
  /** Runs a call with the user's authority. */
  call(method: string, args: unknown): unknown;
  panel(desk: string, method: string, args: unknown): Promise<unknown>;
  notice(level: 'info' | 'warn', title: string, text: string): void;
  changed(): void;
}

interface Phone {
  id: string;
  connection: Connection;
  stream: BiStream;
  topics: Set<string>;
  /** Kept in order. */
  queue: { text: string }[];
  waiting: number;
  /** Prices and metrics: only the newest of each matters, so a slow line falls behind by nothing. */
  latest: Map<string, unknown>;
  pumping: boolean;
  heard: number;
  direct: boolean;
}

/** Lets paired phones see and work the desks. The phone calls this computer; nobody else gets past the first hello. */
export class Remote {
  private endpoint?: Endpoint;
  private starting?: Promise<Endpoint>;
  private pairing?: { code: string; text: string; expires: number; tries: number; timer: NodeJS.Timeout };
  private phones = new Map<string, Phone>();
  private strangers = 0;
  private drafts = new Map<string, { id: string; text: string }>();
  private problem?: string;
  private reachable = false;
  private closed = false;
  private timer = setInterval(() => this.look(), PING_MS);

  /** `local` keeps tests off the internet. */
  constructor(private hooks: RemoteHooks, private local = Boolean(process.env.HARNESS_REMOTE_LOCAL)) {
    if (this.paired().length) void this.start().catch(() => {});
  }

  private paired() {
    return this.hooks.settings()?.phones ?? [];
  }

  private save(change: Partial<RemoteSettings>) {
    this.hooks.save({ keepAwake: true, phones: [], ...this.hooks.settings(), ...change });
  }

  view(): PhonesView {
    return {
      status: this.problem ? 'problem' : this.endpoint ? 'ready' : this.starting ? 'starting' : 'off', reachable: this.reachable, error: this.problem,
      pairing: this.pairing && { text: this.pairing.text, expires: this.pairing.expires },
      online: Object.fromEntries([...this.phones.values()].map((p) => [p.id, { direct: p.direct }])),
    };
  }

  /** Nothing listens until the user pairs a phone. */
  private start(): Promise<Endpoint> {
    this.starting ??= (async () => {
      try {
        const { Endpoint, RelayMode } = await import('@number0/iroh');
        let key = this.hooks.key();
        if (!key) {
          key = randomBytes(32).toString('hex');
          this.hooks.saveKey(key);
          // Phones know this computer by its old key and could not find the new one.
          if (this.paired().length) this.save({ phones: [] });
        }
        const endpoint = await Endpoint.bind({ secretKey: Buffer.from(key, 'hex'), alpns: [Buffer.from(ALPN)] }, this.local ? RelayMode.disabled() : undefined);
        if (this.closed) {
          await endpoint.close();
          throw new Error('Closed');
        }
        this.endpoint = endpoint;
        this.problem = undefined;
        void this.accept(endpoint);
        void endpoint.online().then(() => this.look(), () => {});
        this.hooks.changed();
        return endpoint;
      } catch (e: any) {
        this.starting = undefined;
        this.problem = `Phones cannot connect: ${e.message}`;
        this.hooks.changed();
        throw e;
      }
    })();
    return this.starting;
  }

  /** A fresh code each time. It works once, for five minutes. */
  async pair() {
    this.stopPairing();
    const endpoint = await this.start();
    // From outside, the phone needs the introduction service. On the same Wi-Fi it does not, so do not wait for long.
    if (!this.local) await Promise.race([endpoint.online(), new Promise((r) => setTimeout(r, 6000))]);
    this.reachable = this.isReachable();
    const { EndpointTicket } = await import('@number0/iroh');
    this.stopPairing();
    const code = randomBytes(16).toString('hex');
    this.pairing = { code, tries: 0, text: pairText(EndpointTicket.fromAddr(endpoint.addr()).toString(), code), expires: Date.now() + PAIR_MS, timer: setTimeout(() => this.stopPairing(), PAIR_MS) };
    this.hooks.changed();
  }

  stopPairing() {
    if (!this.pairing) return;
    clearTimeout(this.pairing.timer);
    this.pairing = undefined;
    this.hooks.changed();
  }

  remove(id: string) {
    this.save({ phones: this.paired().filter((p) => p.id !== id) });
    this.hangUp(id, 'unknown');
    if (!this.paired().length && !this.pairing) void this.stop();
    this.hooks.changed();
  }

  keepAwake(on: boolean) {
    this.save({ keepAwake: on });
  }

  private isReachable() {
    return this.endpoint?.homeRelayStatus().some((r) => r.isConnected) ?? false;
  }

  private look() {
    let changed = false;
    for (const p of this.phones.values()) {
      if (Date.now() - p.heard > SILENT_MS * 2) {
        p.connection.close(0n, Buffer.from('quit'));
        continue;
      }
      const direct = p.connection.paths().some((x) => x.isSelected && x.isIp);
      changed ||= direct !== p.direct;
      p.direct = direct;
    }
    const reachable = this.isReachable();
    changed ||= reachable !== this.reachable;
    this.reachable = reachable;
    if (changed) this.hooks.changed();
  }

  private async accept(endpoint: Endpoint) {
    while (!this.closed) {
      const incoming = await endpoint.acceptNext().catch(() => null);
      if (!incoming) return;
      if (this.strangers >= MAX_STRANGERS) {
        void incoming.refuse().catch(() => {});
        continue;
      }
      this.strangers++;
      let known = false;
      const settled = () => {
        if (!known) this.strangers--;
        known = true;
      };
      void (async () => {
        const connection = await (await incoming.accept()).connect();
        await this.serve(connection, settled);
      })().catch(() => {}).finally(settled);
    }
  }

  private async serve(connection: Connection, settled: () => void) {
    const id = connection.remoteId().toString();
    const bye = (why: Goodbye) => connection.close(1n, Buffer.from(why));
    const old = this.paired().find((p) => p.id === id);
    if (old && Date.now() - old.lastSeen > FORGET_MS && !this.phones.has(id)) {
      this.save({ phones: this.paired().filter((p) => p.id !== id) });
      if (!this.pairing) return bye('unknown');
    }
    if (!old && !this.pairing) return bye('unknown');
    const late = setTimeout(() => bye('busy'), HELLO_MS);
    let stream: BiStream;
    let phone: PairedPhone;
    try {
      stream = await connection.acceptBi();
      const { hello } = JSON.parse(await unpack(stream.recv, MAX_HELLO));
      if (hello?.protocol !== PROTOCOL) return bye('version');
      const name = String(hello.name ?? '').replace(/[^\p{L}\p{N} .,'’()_-]/gu, '').trim().slice(0, 40) || 'Phone';
      const known = this.paired().find((p) => p.id === id); // it may have been removed since
      if (hello.code !== undefined) {
        if (!this.rightCode(String(hello.code))) return bye('code');
        if (!known && this.paired().length >= MAX_PHONES) return bye('busy');
        this.stopPairing();
        phone = { id, name, added: Date.now(), lastSeen: Date.now() };
        this.hooks.notice('warn', `${name} is now connected`, 'It can see your workspaces, talk to the AI and trade within your limits. If this was not you, remove it in Settings, Phone.');
      } else if (known) phone = { ...known, name, lastSeen: Date.now() };
      else return bye('unknown');
    } catch {
      return bye('busy');
    } finally {
      clearTimeout(late);
    }
    settled();
    this.save({ phones: [...this.paired().filter((p) => p.id !== id), phone].sort((a, b) => a.added - b.added) });
    this.hangUp(id, 'quit'); // the same phone after a lost line
    const p: Phone = { id, connection, stream, topics: new Set(), queue: [], waiting: 0, latest: new Map(), pumping: false, heard: Date.now(), direct: false };
    this.phones.set(id, p);
    const { EndpointTicket } = await import('@number0/iroh');
    this.send(p, { welcome: { protocol: PROTOCOL, version, computer: os.hostname().replace(/\.local$/, ''), ticket: EndpointTicket.fromAddr(this.endpoint!.addr()).toString() } });
    this.look();
    this.hooks.changed();
    try {
      for (;;) this.heard(p, JSON.parse(await unpack(stream.recv, MAX_FRAME)));
    } catch {
      connection.close(0n, Buffer.from('quit'));
    } finally {
      this.gone(p);
    }
  }

  private rightCode(given: string) {
    const p = this.pairing;
    if (!p || Date.now() > p.expires) return false;
    const [a, b] = [Buffer.from(given), Buffer.from(p.code)];
    if (a.length === b.length && timingSafeEqual(a, b)) return true;
    if (++p.tries >= MAX_TRIES) this.stopPairing();
    return false;
  }

  private hangUp(id: string, why: Goodbye) {
    const p = this.phones.get(id);
    if (!p) return;
    p.connection.close(1n, Buffer.from(why));
    this.gone(p);
  }

  private gone(p: Phone) {
    if (this.phones.get(p.id) !== p) return;
    this.phones.delete(p.id);
    for (const topic of p.topics) void this.hooks.call('unsubscribe', { topic });
    p.topics.clear();
    if (this.closed) return;
    if (this.paired().some((x) => x.id === p.id)) this.save({ phones: this.paired().map((x) => (x.id === p.id ? { ...x, lastSeen: Date.now() } : x)) });
    this.hooks.changed();
  }

  private heard(p: Phone, message: FromPhone) {
    if (this.phones.get(p.id) !== p) return;
    p.heard = Date.now();
    if ('ping' in message) return this.send(p, { pong: message.ping });
    if (!('method' in message)) return;
    const { id, method, args, panel } = message;
    // Answered at once, so that no event can slip in between the picture and its place in the queue.
    if (method === 'snapshot' && !panel) return this.send(p, { id, result: this.picture() });
    void (async () => {
      try {
        const result = panel !== undefined ? await this.hooks.panel(String(panel), String(method), args ?? {}) : await this.run(p, String(method), args ?? {});
        this.send(p, { id, result: result === undefined ? null : result });
      } catch (e: any) {
        this.send(p, { id, error: String(e?.message ?? e).slice(0, 1000) });
      }
    })();
  }

  private run(p: Phone, method: string, args: any) {
    if (!PHONE_CALLS.has(method)) throw new Error('This can only be changed on the computer.');
    if (method === 'subscribe') {
      const topic = String(args.topic);
      if (p.topics.has(topic)) return;
      if (p.topics.size >= 200) throw new Error('Too many live windows');
      const result = this.hooks.call(method, { topic });
      p.topics.add(topic);
      return result;
    }
    if (method === 'unsubscribe') return p.topics.delete(String(args.topic)) ? this.hooks.call(method, { topic: String(args.topic) }) : undefined;
    return this.hooks.call(method, args);
  }

  private picture() {
    const { settings, desks, accounts, strategies, watches, approvals, notices, orders, news, mcp, panels, recordings, equity, memory, limitsAsk } = this.hooks.snapshot();
    // Named one by one, so that a new part does not compile until somebody decides whether phones get it.
    const picture: Snapshot & { drafts: unknown } = {
      desks, accounts, strategies, watches, approvals, notices, orders, news, panels, recordings,
      settings: forPhone('settings', settings) as Settings, mcp: forPhone('mcp', mcp) as Snapshot['mcp'], equity: equity.slice(-1500),
      telegram: { status: 'off' }, phones: { status: 'off', reachable: false, online: {} }, playbooks: [], countsUsage: false,
      memory: { you: '', lessons: '', limits: memory.limits, unsure: [] }, hooks: [], limitsAsk,
      // Layouts and shortcuts are made for a computer. The theme in use is one of the settings.
      custom: undefined,
      // A phone can join while the AI is in the middle of a sentence.
      drafts: Object.fromEntries(this.drafts),
    };
    return picture;
  }

  /** Called with everything the engine tells the window. */
  event(event: string, payload: any) {
    if (event === 'delta') {
      const old = this.drafts.get(payload.deskId);
      this.drafts.set(payload.deskId, { id: payload.id, text: (old?.id === payload.id ? old!.text : '') + payload.delta });
    }
    if (event === 'chat') this.drafts.delete(payload.deskId);
    if (event === 'desks') for (const d of payload) if (d.state !== 'working') this.drafts.delete(d.id);
    if (!this.phones.size) return;
    if (event === 'data' || event === 'metric') {
      for (const p of this.phones.values()) {
        if (event === 'data' && !p.topics.has(payload.topic)) continue;
        p.latest.set(`${event} ${payload.topic ?? payload.id}`, { event, payload });
        void this.pump(p);
      }
      return;
    }
    if (!PHONE_EVENTS.has(event)) return;
    const text = redact(JSON.stringify({ event, payload: forPhone(event, payload) }));
    for (const p of this.phones.values()) this.queue(p, text);
  }

  private send(p: Phone, message: ToPhone) {
    this.queue(p, redact(JSON.stringify(message)));
  }

  private queue(p: Phone, text: string) {
    p.queue.push({ text });
    p.waiting += text.length;
    if (p.waiting > MAX_WAITING) return this.hangUp(p.id, 'busy'); // it starts again with a fresh picture
    void this.pump(p);
  }

  private async pump(p: Phone) {
    if (p.pumping) return;
    p.pumping = true;
    try {
      while (this.phones.get(p.id) === p) {
        const next = p.queue.shift();
        if (next) {
          p.waiting -= next.text.length;
          await p.stream.send.writeAll(pack(next.text));
          continue;
        }
        const [entry] = p.latest;
        if (!entry) return;
        p.latest.delete(entry[0]);
        await p.stream.send.writeAll(pack(redact(JSON.stringify(entry[1]))));
      }
    } catch {
      this.gone(p);
    } finally {
      p.pumping = false;
    }
  }

  private async stop() {
    const endpoint = this.endpoint;
    this.endpoint = undefined;
    this.starting = undefined;
    this.reachable = false;
    for (const id of [...this.phones.keys()]) this.hangUp(id, 'quit');
    await endpoint?.close().catch(() => {});
  }

  async close() {
    this.closed = true;
    clearInterval(this.timer);
    if (this.pairing) clearTimeout(this.pairing.timer);
    await this.stop();
  }
}
