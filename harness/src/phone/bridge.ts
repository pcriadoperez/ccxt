import { panelCsp, panelDocument } from '../main/panel';
import type { AccountView, PanelSpec } from '../shared/types';
import { Link, type LinkState, type Pipe } from './link';

/** Runs before the interface and gives it the same `window.harness` the desktop has, over the line to the computer. */
const native = (message: Record<string, unknown>): Promise<any> => (window as any).webkit.messageHandlers.native.postMessage(message);

let onText = (_: string) => {};
let onClosed = (_: string) => {};
const listeners = new Set<(event: string, payload: any) => void>();
const watchers = new Set<(state: LinkState) => void>();
let live = false;

const pipe: Pipe = {
  connect: (ticket) => native({ op: 'connect', ticket }),
  send: (text) => native({ op: 'send', text }),
  close: () => void native({ op: 'close' }),
  onText: (l) => { onText = l; },
  onClosed: (l) => { onClosed = l; },
};

const watchMoney = (accounts: AccountView[]) => { live = accounts.some((a) => a.env === 'live'); };
/** The rules are in the page as well as in the answer that carries it. */
const sealed = (p: PanelSpec) => panelDocument(p).replace('<head>', `<head><meta http-equiv="Content-Security-Policy" content="${panelCsp({ all: false, sites: [] })}">`);
/** Panels are served by the native side, with rules that give them no network. */
const keepPanels = (panels: PanelSpec[]) => native({ op: 'panels', panels: Object.fromEntries(panels.map((p) => [p.id, sealed(p)])) });

const emit = (event: string, payload: any) => {
  if (event === 'accounts') watchMoney(payload);
  if (event === 'panels') return void keepPanels(payload).then(() => listeners.forEach((l) => l(event, payload)));
  listeners.forEach((l) => l(event, payload));
};

const start = (window as any).phoneStart as { name: string; computer?: string; platform?: string; panels?: string };
const link = new Link({
  pipe, name: start.name,
  load: () => (start.computer ? JSON.parse(start.computer) : undefined),
  save: (computer) => void native({ op: 'save', computer: computer ? JSON.stringify(computer) : null }),
  event: emit,
  changed: (state) => watchers.forEach((w) => w(state)),
});

/** What the native side calls. */
(window as any).phoneNative = {
  text: (text: string) => onText(text),
  closed: (why: string) => onClosed(why),
  update: (state: string) => listeners.forEach((l) => l('update', JSON.parse(state))),
  wake: () => link.wake(),
  sleep: () => link.sleep(),
  /** Android's back gesture. False when there is nothing to close. */
  back: () => {
    const open = [...document.querySelectorAll('dialog[open]')].pop() as HTMLDialogElement | undefined;
    const shade = document.querySelector<HTMLElement>('.shade');
    if (open) open.close(); else shade?.click();
    return Boolean(open || shade);
  },
};

/** With real money around, whoever holds the phone has to prove who they are. Halting and declining never ask. */
const RISKY: Record<string, (args: any) => string | false> = {
  order: () => 'Send this order',
  decide: (args) => args.ok && 'Approve this',
  resume: () => 'Let trading resume',
  strategyStart: () => 'Start this strategy',
};

window.harness = {
  platform: start.platform ?? 'ios',
  async call(method, args: any) {
    const reason = live && RISKY[method]?.(args);
    if (reason && !(await native({ op: 'confirm', reason }))) throw new Error('Not confirmed, so nothing was sent.');
    const result = await link.call(method, args);
    if (method === 'snapshot') {
      watchMoney(result.accounts);
      await keepPanels(result.panels);
    }
    return result;
  },
  panel: (desk, method, args) => link.call(method, args, desk),
  vault: async () => ({ persistent: true }),
  /** Android only. An iPhone gets its updates from the App Store. */
  update: async (action) => (start.platform === 'android' ? native({ op: 'update', action }) : { phase: 'off' }),
  openData: async () => {},
  on: (listener) => void listeners.add(listener),
  phone: {
    panels: start.panels,
    state: () => link.state,
    watch: (watcher) => { watchers.add(watcher); return () => watchers.delete(watcher); },
    scan: () => native({ op: 'scan' }),
    pair: (text) => link.pair(text),
    forget: () => link.forget(),
  },
};
if (link.state.phase !== 'unpaired') link.wake();
