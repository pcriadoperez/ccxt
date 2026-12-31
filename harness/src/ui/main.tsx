import { Logo } from './logo';
import '@fontsource/ibm-plex-sans/latin-400.css';
import '@fontsource/ibm-plex-sans/latin-600.css';
import '@fontsource/ibm-plex-sans-condensed/latin-400.css';
import '@fontsource/ibm-plex-sans-condensed/latin-600.css';
import '@fontsource/ibm-plex-mono/latin-400.css';
import '@fontsource/vt323/latin-400.css';
import 'react-grid-layout/css/styles.css';
import './styles.css';
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createRoot } from 'react-dom/client';
import { GridLayout, useContainerWidth } from 'react-grid-layout';
import type { Desk, Notice } from '../shared/types';
import { Icon } from './chartwidget';
import { Chat, Composer, type Held } from './chat';
import { Journal } from './journal';
import { LinkBanner, phone, PhoneGate, useLink } from './phone';
import { setLook } from './theme';
import { ago, signed, tone, usd } from './format';
import { Modal, ProviderForm, RestartToUpdate, SettingsDialog, UsageQuestion, type SettingsTab } from './settings';
import { call, load, useAction, useApp, useStore } from './store';
import { Widget } from './widgets';

const STATE: Record<Desk['state'], string> = { idle: '', working: 'Working', blocked: 'Needs you', watching: 'Watching' };

const EXAMPLES = [
  'Watch BTC, ETH and SOL for arbitrage between OKX, KuCoin and Bitget, and paper trade it when it pays after fees',
  'Build a trend strategy for ETH on 1 hour candles, backtest it, and show me honestly how it compares to holding',
  'Compare funding rates across exchanges and explain the best carry trade right now',
  'Tell me when BTC moves more than 2% in 30 minutes, with the headlines that might explain it',
];

/** Room for one thing at a time: a phone, or a tablet held upright beside another app. The desktop window never gets this small. */
const narrow = matchMedia('(max-width: 760px)');
const useNarrow = () => useSyncExternalStore((l) => { narrow.addEventListener('change', l); return () => narrow.removeEventListener('change', l); }, () => narrow.matches);

function Rail({ active, onPick, onOpen, onJournal }: { active: string; onPick: (id: string) => void; onOpen: (t: SettingsTab) => void; onJournal: () => void }) {
  const small = useNarrow();
  const { desks } = useApp();
  const [editing, setEditing] = useState<string>();
  const [removing, setRemoving] = useState<Desk>();
  return (
    <nav className="rail" aria-label="Workspaces">
      <h2>Workspaces</h2>
      {desks.map((d) => (
        <div key={d.id} className="desk" aria-current={d.id === active ? 'page' : undefined}>
          {editing === d.id ? (
            <input autoFocus aria-label="Workspace name" defaultValue={d.name} onBlur={(e) => { setEditing(undefined); void call('renameDesk', { deskId: d.id, name: e.target.value }); }} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()} />
          ) : (
            <button className="pick" title="Double-click to rename" onClick={() => onPick(d.id)} onDoubleClick={() => setEditing(d.id)}>
              <span>{d.name}</span>{STATE[d.state] && <small className={d.state}><i />{STATE[d.state]}</small>}
            </button>
          )}
          <button className="icon" aria-label={`Close ${d.name}`} onClick={() => setRemoving(d)}>×</button>
        </div>
      ))}
      <button className="add" onClick={() => void call('addDesk').then(onPick)}>Add a workspace</button>
      <span className="grow" />
      {small
        ? <div className="more"><button onClick={onJournal}><Icon d={BARS} />Journal</button><button onClick={() => onOpen(phone ? 'phone' : 'ai')}><Icon d={SLIDERS} />Settings</button><button onClick={() => onOpen('about')}><Logo size={18} />About</button></div>
        : <button className="brand" title="About CCXT Harness" aria-label="About CCXT Harness" onClick={() => onOpen('about')}><Logo size={27} /></button>}
      {removing && (
        <Modal label="Close workspace" onClose={() => setRemoving(undefined)}>
          <div className="confirm"><h2>Close “{removing.name}”?</h2><p>This deletes its chat, stops and deletes its strategies, and removes its watches. Balances and order history stay.</p>
            <div className="bar"><button className="danger" onClick={() => { void call('removeDesk', { deskId: removing.id }); setRemoving(undefined); }}>Close workspace</button><button onClick={() => setRemoving(undefined)}>Keep it</button></div></div>
        </Modal>
      )}
    </nav>
  );
}

const BELL = 'M4 12.5h10c-1-1.2-1.5-2.4-1.5-5a3.5 3.5 0 0 0-7 0c0 2.6-.5 3.8-1.5 5ZM7.5 15a1.6 1.6 0 0 0 3 0M9 4V2.8';
const SLIDERS = 'M2.5 5.5h6M12.5 5.5h3M2.5 12.5h3M9.5 12.5h6M10.5 3.5a2 2 0 1 0 0 4a2 2 0 1 0 0-4M7.5 10.5a2 2 0 1 0 0 4a2 2 0 1 0 0-4';
const BARS = 'M3 15.5h12M4.5 12.5v-4M9 12.5v-9M13.5 12.5V7';
const MENU = 'M2.5 5h13M2.5 9h13M2.5 13h13';
const STOP = 'M6.2 2h5.6L16 6.2v5.6L11.8 16H6.2L2 11.8V6.2ZM6.8 6.8h4.4v4.4H6.8Z';

/** On a small screen this is an icon among others, so one stray touch must not cancel every order. The first tap says what the second does. */
function Halt({ small, onHalt }: { small: boolean; onHalt: () => void }) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const late = setTimeout(() => setArmed(false), 4000);
    return () => clearTimeout(late);
  }, [armed]);
  const what = 'Stops every strategy and cancels every open order. Positions stay.';
  if (!small) return <button className="halt" title={what} onClick={onHalt}>Halt trading</button>;
  if (!armed) return <button className="halt" aria-label="Halt trading" title={what} onClick={() => setArmed(true)}><Icon d={STOP} /></button>;
  return <button className="halt armed" onClick={onHalt}>Tap again to halt</button>;
}

function Top({ onSettings, onJournal, onPick, desk, onMenu }: { onSettings: (t: SettingsTab) => void; onJournal: () => void; onPick: (id: string) => void; desk?: Desk; onMenu: () => void }) {
  const { accounts, settings, approvals, notices } = useApp();
  const [list, setList] = useState(false);
  const { run } = useAction();
  const small = useNarrow();
  const total = (real: boolean) => {
    const set = accounts.filter((a) => (a.env === 'live') === real);
    if (!set.length) return null;
    const now = set.reduce((s, a) => s + a.equityUsd, 0);
    const day = set.reduce((s, a) => s + (a.dayStartUsd ? a.equityUsd - a.dayStartUsd : 0), 0);
    return <div className="total"><small>{real ? 'Real money' : 'Paper and test'}</small><b className="num">{usd(now)}</b><span className={`num ${tone(Math.round(day * 100))}`}>{signed(day)} today</span></div>;
  };
  return (
    <header className="top">
      {desk && <button className="burger" aria-label="Menu" onClick={onMenu}><Icon d={MENU} /></button>}
      {desk && <button className="menu" tabIndex={-1} onClick={onMenu}><span>{desk.name}</span>{STATE[desk.state] && <small className={desk.state}><i />{STATE[desk.state]}</small>}</button>}
      {total(true)}{total(false)}
      <span className="grow" />
      {approvals.length > 0 && <button className="needs" onClick={() => approvals[0].deskId && onPick(approvals[0].deskId)}>{approvals.length === 1 ? '1 decision needs you' : `${approvals.length} decisions need you`}</button>}
      <div className="relative">
        <button aria-expanded={list} aria-label="Alerts" onClick={() => setList(!list)}>{small ? <Icon d={BELL} /> : 'Alerts'}</button>
        {list && <div className="popover">{notices.length ? [...notices].reverse().slice(0, 40).map((n) => <div key={n.id} className={`alert ${n.level}`}><b>{n.title}</b><p>{n.text}</p><small>{ago(n.time)}</small></div>) : <p className="empty">No alerts yet.</p>}</div>}
      </div>
      <RestartToUpdate className="primary" />
      {!small && <button title="What your trading really made, after fees and funding" onClick={onJournal}>Journal</button>}
      {!small && <button onClick={() => onSettings('ai')}>Settings</button>}
      {settings.halted
        ? <button className="resume" onClick={() => run(() => call('resume'))}>Trading is halted. Resume</button>
        : <Halt small={small} onHalt={() => void run(() => call('halt'))} />}
    </header>
  );
}

function Toasts() {
  const { notices } = useApp();
  const [shown, setShown] = useState<Notice[]>([]);
  const seen = useRef(new Set(notices.map((n) => n.id)));
  useEffect(() => {
    const fresh = notices.filter((n) => !seen.current.has(n.id));
    fresh.forEach((n) => seen.current.add(n.id));
    if (!fresh.length) return;
    setShown((s) => [...s, ...fresh].slice(-4));
    for (const n of fresh) if (n.level !== 'critical') setTimeout(() => setShown((s) => s.filter((x) => x.id !== n.id)), 12_000);
  }, [notices]);
  return <div className="toasts" role="status">{shown.map((n) => <div key={n.id} className={`alert ${n.level}`}><b>{n.title}</b><p>{n.text}</p><button className="icon" aria-label="Dismiss" onClick={() => setShown((s) => s.filter((x) => x.id !== n.id))}>×</button></div>)}</div>;
}

/** These fill the height they are given. The others are as tall as what they hold. */
const ROOMY = new Set(['chart', 'book', 'equity', 'metric', 'compare', 'panel']);

function Workspace({ desk }: { desk: Desk }) {
  const { width, containerRef, mounted } = useContainerWidth();
  const layout = useMemo(() => desk.widgets.map((w) => ({ i: w.id, x: w.x, y: w.y, w: w.w, h: w.h, minW: 2, minH: 2 })), [desk.widgets]);
  const [full, setFull] = useState<string>();
  const alone = desk.widgets.find((w) => w.id === full);
  const save = (next: readonly any[]) => {
    const moved = next.some((n) => { const w = desk.widgets.find((x) => x.id === n.i); return w && (w.x !== n.x || w.y !== n.y || w.w !== n.w || w.h !== n.h); });
    if (moved) void call('moveWidgets', { deskId: desk.id, widgets: next.map((n) => ({ id: n.i, x: n.x, y: n.y, w: n.w, h: n.h })) });
  };
  const small = useNarrow();
  if (alone) return <main className="workspace"><div className="widget fill expanded"><Widget widget={alone} deskId={desk.id} expanded onExpand={() => setFull(undefined)} /></div></main>;
  // The same windows in the same reading order, one below the other. Where they stand on the desktop is left alone.
  if (small) return (
    <main className="workspace stacked">
      {[...desk.widgets].sort((a, b) => a.y - b.y || a.x - b.x).map((w) => <div key={w.id} className="widget" style={ROOMY.has(w.kind) ? { height: Math.min(w.h * 41, 420) } : { maxHeight: 420 }}><Widget widget={w} deskId={desk.id} onExpand={() => setFull(w.id)} /></div>)}
    </main>
  );
  return (
    <main className="workspace" ref={containerRef as any}>
      {mounted && <GridLayout width={width} layout={layout} gridConfig={{ cols: 12, rowHeight: 40, margin: [1, 1], containerPadding: [0, 0] }} dragConfig={{ enabled: true, handle: '.grip' }} onDragStop={save} onResizeStop={save}>
        {desk.widgets.map((w) => <div key={w.id} className="widget"><Widget widget={w} deskId={desk.id} onExpand={() => setFull(w.id)} /></div>)}
      </GridLayout>}
    </main>
  );
}

function Start({ desk, onNeedProvider }: { desk: Desk; onNeedProvider: (held: Held) => void }) {
  const { settings, accounts } = useApp();
  return (
    <main className="start">
      <div>
        <Logo size={45} />
        <h1>What should this workspace do?</h1>
        <Composer desk={desk} big onNeedProvider={onNeedProvider} />
        <ul>{EXAMPLES.map((e) => <li key={e}><button onClick={() => (settings.activeProvider ? void call('chat', { deskId: desk.id, text: e }) : onNeedProvider({ text: e, files: [] }))}>{e}</button></li>)}</ul>
        <p className="muted">{accounts.every((a) => a.env === 'paper') ? 'Trading on paper: live prices, simulated money. Add real accounts in Settings when you are ready.' : 'It uses paper accounts unless you name a real one.'}</p>
      </div>
    </main>
  );
}

/** macOS asks for the Mac password when an app it has not seen before opens its saved keys. */
function Starting() {
  const [unlocking, setUnlocking] = useState(false);
  useEffect(() => {
    const look = () => void window.harness.vault().then((v) => setUnlocking(Boolean(v.unlocking)));
    const t = setInterval(look, 700);
    return () => clearInterval(t);
  }, []);
  return <div className="empty center"><p>{unlocking ? 'Opening your saved keys…' : 'Starting the engine…'}</p>{unlocking && <p>If macOS asks for your Mac password, enter it and choose <b>Always Allow</b>. With Allow, it asks again next time.</p>}</div>;
}

function App() {
  const state = useStore();
  const [picked, setPicked] = useState(() => localStorage.getItem('desk') ?? '');
  const [settings, setSettings] = useState<SettingsTab>();
  const [held, setHeld] = useState<Held>();
  const [journal, setJournal] = useState(false);
  const [asked, setAsked] = useState(false);
  const small = useNarrow();
  const link = useLink();
  const [menu, setMenu] = useState(false);
  const [view, setView] = useState<'desk' | 'ai'>('desk');
  useEffect(() => {
    const open = (e: Event) => setSettings((e as CustomEvent).detail);
    window.addEventListener('settings', open);
    return () => window.removeEventListener('settings', open);
  }, []);
  const look = state?.settings.look;
  useEffect(() => setLook(look), [look]);
  if (!state) return <Starting />;
  const desk = state.desks.find((d) => d.id === picked) ?? state.desks[0];
  const pick = (id: string) => { setMenu(false); setPicked(id); localStorage.setItem('desk', id); };
  const waiting = state.approvals.filter((a) => !a.deskId || a.deskId === desk.id).length;
  const split = desk.widgets.length > 0;
  const started = desk.chat.length > 0 || desk.widgets.length > 0;
  return (
    <div className={`app ${menu ? 'menu-open' : ''} ${link && link.phase !== 'online' ? 'away' : ''}`}>
      <Rail active={desk.id} onPick={pick} onOpen={(t) => { setMenu(false); setSettings(t); }} onJournal={() => { setMenu(false); setJournal(true); }} />
      {menu && <button className="shade" aria-label="Close the menu" onClick={() => setMenu(false)} />}
      <Top onSettings={setSettings} onJournal={() => setJournal(true)} onPick={(id) => { pick(id); setView('ai'); }} desk={small ? desk : undefined} onMenu={() => setMenu(true)} />
      <LinkBanner />
      <div className={`stage ${split ? `split-view show-${view}` : ''}`}>
        {!started ? <Start key={desk.id} desk={desk} onNeedProvider={setHeld} /> : (
          <>
            {desk.widgets.length > 0 && <Workspace key={desk.id} desk={desk} />}
            <Chat desk={desk} onNeedProvider={setHeld} />
          </>
        )}
      </div>
      {small && split && (
        <nav className="tabs" aria-label="View">
          <button aria-pressed={view === 'desk'} onClick={() => setView('desk')}>Workspace</button>
          <button aria-pressed={view === 'ai'} onClick={() => setView('ai')}>AI{waiting > 0 ? <b className="count">{waiting}</b> : desk.state === 'working' && <i className="pulse" aria-label="Working" />}</button>
        </nav>
      )}
      <Toasts />
      {settings && <SettingsDialog tab={settings} onClose={() => setSettings(undefined)} />}
      {journal && <Modal label="Journal" onClose={() => setJournal(false)}><div className="sheet"><div className="bar"><h2 className="grow">Journal</h2><button onClick={() => setJournal(false)}>Close</button></div><Journal /></div></Modal>}
      {state.countsUsage && !state.settings.usage && !asked && <UsageQuestion onDone={() => setAsked(true)} />}
      {held !== undefined && (
        <Modal label="Choose your AI" onClose={() => setHeld(undefined)}>
          <div className="confirm wide"><h2>Which AI should run your workspace?</h2><p>Your message is kept and sent as soon as this is set up.</p>
            <ProviderForm onSaved={() => { void call('chat', { deskId: desk.id, ...held }); setHeld(undefined); }} /></div>
        </Modal>
      )}
    </div>
  );
}

document.documentElement.dataset.platform = window.harness.platform;
createRoot(document.getElementById('root')!).render(phone ? <PhoneGate><App /></PhoneGate> : <App />);
if (!phone) void load(); // the phone loads when it has reached the computer
