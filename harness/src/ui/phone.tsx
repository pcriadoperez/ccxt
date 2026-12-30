import { useEffect, useState, type ReactNode } from 'react';
import type { LinkState } from '../phone/link';
import { Logo } from './logo';
import { useAction, useStore } from './store';

/** Set in the phone app only. */
export const phone = window.harness.phone;

export function useLink(): LinkState | undefined {
  const [state, setState] = useState(phone?.state());
  useEffect(() => phone?.watch(setState), []);
  return state;
}

function Pair({ problem }: { problem?: string }) {
  const { run, error, busy } = useAction();
  const [typing, setTyping] = useState(false);
  const [text, setText] = useState('');
  const pair = (code: string) => run(() => phone!.pair(code));
  return (
    <main className="pair-phone">
      <Logo size={54} />
      <h1>Connect to your computer</h1>
      <ol className="steps"><li>Open the app on your computer.</li><li>Go to Settings, Phone and choose <b>Connect a phone</b>.</li><li>Scan the code it shows.</li></ol>
      <button className="primary" disabled={busy} onClick={() => void run(async () => { const code = await phone!.scan(); if (code) await phone!.pair(code); })}>{busy ? 'Connecting' : 'Scan the code'}</button>
      {typing
        ? <form onSubmit={(e) => { e.preventDefault(); void pair(text); }}><input autoFocus aria-label="Code as text" autoCapitalize="none" autoCorrect="off" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} placeholder="ccxt-app:…" /><button disabled={busy || !text.trim()}>Connect</button></form>
        : <button className="link" onClick={() => setTyping(true)}>Paste the code instead</button>}
      {(error || problem) && <p className="error" role="alert">{error || problem}</p>}
      <p className="muted">Your keys and strategies stay on the computer. This phone is a window onto it, over an encrypted line only the two of them can read.</p>
    </main>
  );
}

const clock = (t: number) => new Date(t).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

export function LinkBanner() {
  const link = useLink();
  if (!link || link.phase === 'online') return null;
  return <div className={`link-banner ${link.phase}`} role="status">{link.problem || (link.phase === 'connecting' ? `Connecting to ${link.computer?.name ?? 'your computer'}` : `${link.computer?.name ?? 'Your computer'} is out of reach${link.heard ? `. This is how it was at ${clock(link.heard)}` : '. Check that it is on and awake'}`)}</div>;
}

export function PhoneGate({ children }: { children: ReactNode }) {
  const link = useLink()!;
  const state = useStore();
  if (link.phase === 'unpaired') return <Pair problem={link.problem} />;
  if (!state) return <div className="empty center"><div className="pair-phone"><Logo size={54} /><p>{link.phase === 'offline' ? `${link.computer?.name ?? 'Your computer'} is out of reach. Check that it is on, awake and running the app.` : `Connecting to ${link.computer?.name ?? 'your computer'}`}</p>{link.problem && <p className="error">{link.problem}</p>}{link.phase === 'offline' && <button className="link" onClick={() => phone!.forget()}>Connect to another computer</button>}</div></div>;
  return children;
}

/** In place of the desktop's settings, which only the desktop may change. */
export function PhoneSettings() {
  const link = useLink()!;
  const [sure, setSure] = useState(false);
  return (
    <>
      <div className="item"><div><b>{link.computer?.name}</b><small>{link.phase === 'online' ? 'Connected' : link.heard ? `Last heard at ${clock(link.heard)}` : 'Not connected'}</small><small>Desktop version {link.computer?.version}</small></div></div>
      <p>Keys, account limits, AI providers and connectors can only be changed on the computer.</p>
      {sure ? <button className="danger" onClick={() => phone!.forget()}>Really disconnect</button> : <button onClick={() => setSure(true)}>Disconnect this phone</button>}
      <p className="muted">To cut off a lost phone, open Settings, Phone on the computer and remove it there.</p>
    </>
  );
}
