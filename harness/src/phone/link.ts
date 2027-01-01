import { PING_MS, PROTOCOL, SILENT_MS, readPairText, type FromPhone, type ToPhone } from '../shared/remote';

/** The encrypted line to one computer. The phone apps provide it in Swift and Kotlin, tests in Node. */
export interface Pipe {
  /** Ends when the line is open. Everything after that arrives through the two listeners. */
  connect(ticket: string): Promise<void>;
  send(text: string): Promise<void>;
  close(): void;
  onText(listener: (text: string) => void): void;
  /** `why` is what the computer said when it hung up, if anything. */
  onClosed(listener: (why: string) => void): void;
}

export interface Computer { ticket: string; name: string; version: string }

export interface LinkState {
  phase: 'unpaired' | 'connecting' | 'online' | 'offline';
  computer?: Computer;
  /** When it last heard from the computer. */
  heard?: number;
  problem?: string;
}

export interface LinkHooks {
  pipe: Pipe;
  name: string;
  load(): Computer | undefined;
  save(computer: Computer | undefined): void;
  event(event: string, payload: any): void;
  changed(state: LinkState): void;
}

const CONNECT_MS = 20_000;
const LOST = 'The connection to your computer was lost. Check whether this went through before you try again.';
const AWAY = 'Your computer is not connected, so nothing was sent.';

export class Link {
  state: LinkState;
  private calls = new Map<number, { resolve(v: any): void; reject(e: Error): void }>();
  private nextId = 1;
  private run = 0;
  private open = false;
  private tries = 0;
  private asleep = false;
  /** The hello under way brings a code, so a refusal is about the code. */
  private pairing = false;
  private retry?: ReturnType<typeof setTimeout>;
  private beat?: ReturnType<typeof setInterval>;
  private greeted?: { resolve(): void; reject(e: Error): void };

  constructor(private hooks: LinkHooks) {
    const computer = hooks.load();
    this.state = { phase: computer ? 'connecting' : 'unpaired', computer };
    hooks.pipe.onText((text) => this.text(text));
    hooks.pipe.onClosed((why) => this.closed(why));
  }

  private set(change: Partial<LinkState>) {
    this.state = { ...this.state, ...change };
    this.hooks.changed(this.state);
  }

  /** Also called when the app comes back to the front: iOS cuts connections of apps it puts to sleep. */
  wake() {
    this.asleep = false;
    if (this.state.phase === 'unpaired') return;
    if (this.state.phase === 'online') {
      // It may have died while the app slept. Ask, and give it little time to answer.
      const heard = this.state.heard;
      const run = this.run;
      this.ping();
      setTimeout(() => { if (run === this.run && this.state.phase === 'online' && this.state.heard === heard) this.drop(''); }, 2500);
      return;
    }
    if (this.greeted) return;
    this.tries = 0;
    void this.dial();
  }

  sleep() {
    this.asleep = true;
    clearTimeout(this.retry);
  }

  private async dial() {
    const { computer } = this.state;
    if (!computer) return;
    this.set({ phase: this.tries > 1 ? 'offline' : 'connecting' });
    await this.greet(computer.ticket).catch(() => {});
  }

  private async greet(ticket: string, code?: string) {
    clearTimeout(this.retry);
    const run = ++this.run;
    this.open = false;
    this.hooks.pipe.close();
    const done = new Promise<void>((resolve, reject) => (this.greeted = { resolve, reject }));
    done.catch(() => {}); // a refusal may come before anyone waits for it
    const late = setTimeout(() => run === this.run && this.closed(''), CONNECT_MS);
    this.pairing = code !== undefined;
    try {
      await this.hooks.pipe.connect(ticket);
      if (run === this.run) {
        this.open = true;
        await this.say({ hello: { protocol: PROTOCOL, name: this.hooks.name, code } });
      }
    } catch {
      // When the computer hung up, the reason arrives a moment after the failure.
      setTimeout(() => run === this.run && this.closed(''), 400);
    }
    try {
      await done;
    } finally {
      clearTimeout(late);
    }
  }

  async pair(text: string) {
    const { ticket, code } = readPairText(text);
    this.set({ problem: undefined });
    try {
      await this.greet(ticket, code);
    } catch (e: any) {
      throw new Error(e.message || 'Could not reach your computer. Check that the app is open there and that this phone is online. If you are on the same Wi-Fi, allow access to the local network if the phone asks.');
    }
  }

  forget(problem?: string) {
    this.run++;
    clearTimeout(this.retry);
    this.stop(AWAY);
    this.hooks.pipe.close();
    this.hooks.save(undefined);
    this.state = { phase: 'unpaired', problem };
    this.hooks.changed(this.state);
  }

  private stop(why: string) {
    this.open = false;
    clearInterval(this.beat);
    for (const c of this.calls.values()) c.reject(new Error(why));
    this.calls.clear();
  }

  private drop(why: string) {
    this.hooks.pipe.close();
    this.closed(why);
  }

  private closed(why: string) {
    const greeted = this.greeted;
    this.greeted = undefined;
    const wasUp = this.open || Boolean(greeted);
    this.stop(LOST);
    this.run++;
    if (!wasUp && this.state.phase === 'unpaired') return;
    const said = why === 'code' || (why === 'unknown' && this.pairing) ? 'This code was already used or is too old. Show a new one on the computer.'
      : why === 'version' ? 'The desktop app and this app are from different versions. Update both.'
      : why === 'unknown' ? 'This phone is not connected to that computer any more. Scan a new code to connect again.' : '';
    greeted?.reject(new Error(said));
    if (why === 'unknown' && this.state.computer && !this.pairing) return this.forget(said);
    if (!this.state.computer) return;
    this.tries++;
    this.set({ phase: this.tries > 1 ? 'offline' : 'connecting', problem: said || undefined });
    if (this.asleep) return;
    clearTimeout(this.retry);
    this.retry = setTimeout(() => void this.dial(), why === 'version' ? 60_000 : Math.min(15_000, 500 * 2 ** this.tries));
  }

  private say(message: FromPhone) {
    return this.hooks.pipe.send(JSON.stringify(message));
  }

  private ping() {
    void this.say({ ping: Date.now() }).catch(() => {});
  }

  private text(text: string) {
    const m: ToPhone = JSON.parse(text);
    this.state.heard = Date.now();
    if ('welcome' in m) {
      const { ticket, computer: name, version } = m.welcome;
      const computer = { ticket, name, version };
      this.hooks.save(computer);
      this.tries = 0;
      this.pairing = false;
      const greeted = this.greeted;
      this.greeted = undefined;
      clearInterval(this.beat);
      this.beat = setInterval(() => {
        if (this.asleep) return;
        if (Date.now() - this.state.heard! > SILENT_MS) return this.drop('');
        this.ping();
      }, PING_MS);
      this.set({ phase: 'online', computer, problem: undefined });
      greeted?.resolve();
      return this.hooks.event('ready', null);
    }
    if ('event' in m) return this.hooks.event(m.event, m.payload);
    if ('id' in m) {
      const call = this.calls.get(m.id);
      this.calls.delete(m.id);
      if (m.error !== undefined) call?.reject(new Error(m.error));
      else call?.resolve(m.result);
    }
  }

  /** Never sent twice: an order that got no answer may still have gone through. */
  call(method: string, args?: unknown, panel?: string): Promise<any> {
    if (this.state.phase !== 'online') return Promise.reject(new Error(AWAY));
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.calls.set(id, { resolve, reject });
      this.say({ id, method, args, panel }).catch(() => {
        this.calls.delete(id);
        reject(new Error(LOST));
      });
    });
  }
}
