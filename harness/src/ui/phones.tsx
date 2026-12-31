import { useEffect, useState } from 'react';
import { renderSVG } from 'uqr';
import { ago } from './format';
import { call, useAction, useApp } from './store';

/** Pairing and the list of phones, in the desktop's settings. */
export function Phones() {
  const { phones, settings } = useApp();
  const { run, error, busy } = useAction();
  const [removing, setRemoving] = useState<string>();
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 5000);
    return () => { clearInterval(t); void call('phonePairStop').catch(() => {}); };
  }, []);
  const { pairing } = phones;
  const list = settings.remote?.phones ?? [];
  return (
    <>
      <h4>Phone app</h4>
      <p>See your workspaces on your phone, talk to the AI and trade from it, at home or away. The phone connects straight to this computer over an encrypted line. Your exchange keys never leave this computer.</p>
      {list.map((p) => {
        const on = phones.online[p.id];
        return (
          <div className="item" key={p.id}><div><b>{p.name}</b><small className={on ? 'up' : ''}>{on ? `Connected${on.direct ? ' directly' : ' through a relay that cannot read it'}` : `Last here ${ago(p.lastSeen)}`}</small></div><span className="grow" />
            {removing === p.id ? <button className="danger" onClick={() => void run(() => call('phoneRemove', { id: p.id }))}>Really remove</button> : <button onClick={() => setRemoving(p.id)}>Remove</button>}</div>
        );
      })}
      {pairing ? (
        <div className="pairing">
          <div className="qr" role="img" aria-label="Code to scan with the phone app" dangerouslySetInnerHTML={{ __html: renderSVG(pairing.text, { border: 2 }) }} />
          <div><p>Open the app on your phone and scan this.</p><p className="muted">It works once, for {Math.max(1, Math.ceil((pairing.expires - Date.now()) / 60_000))} more min. Whoever scans it gets in, so do not share a picture of it.</p>
            {!phones.reachable && <p className="warn">The service that introduces the two from outside did not answer yet. On the same Wi-Fi this still works.</p>}
            <div className="bar"><button onClick={() => void run(() => navigator.clipboard.writeText(pairing.text))}>Copy as text</button><button onClick={() => void run(() => call('phonePairStop'))}>Cancel</button></div></div>
        </div>
      ) : <button className="primary" disabled={busy} onClick={() => void run(() => call('phonePair'))}>{busy ? 'Making a code' : list.length ? 'Connect another phone' : 'Connect a phone'}</button>}
      {(error || phones.error) && <p className="error">{error || phones.error}</p>}
      {list.length > 0 && <label className="check"><input type="checkbox" checked={settings.remote!.keepAwake} onChange={(e) => void call('phoneKeepAwake', { on: e.target.checked })} /><span>Keep this computer awake<small>So your phone can reach it. The screen can still turn off. Closing a laptop puts it to sleep anyway.</small></span></label>}
    </>
  );
}
