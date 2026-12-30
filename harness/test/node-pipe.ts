import { Endpoint, EndpointTicket, RelayMode, type Connection, type BiStream } from '@number0/iroh';
import { ALPN, MAX_FRAME } from '../src/shared/remote';
import { pack, unpack } from '../src/shared/frames';
import type { Pipe } from '../src/phone/link';

/** Does in Node what the iPhone app does in Swift, over a real iroh connection. */
export async function nodePipe(secretKey?: Uint8Array): Promise<Pipe & { id: string; quit(): Promise<void>; raw(text: string): Promise<void> }> {
  const endpoint = await Endpoint.bind({ secretKey }, RelayMode.disabled());
  let current: { connection: Connection; stream?: BiStream } | undefined;
  let onText = (_: string) => {};
  let onClosed = (_: string) => {};
  let last = Promise.resolve();
  const pipe = {
    id: endpoint.id().toString(),
    async connect(ticket: string) {
      pipe.close();
      const connection = await endpoint.connect(EndpointTicket.fromString(ticket).endpointAddr(), Buffer.from(ALPN));
      const me = { connection, stream: await connection.openBi() };
      current = me;
      void (async () => {
        try { for (;;) { const text = await unpack(me.stream.recv, MAX_FRAME); if (current === me) onText(text); } } catch { /* closed */ }
        const why = /closed by peer: (\w+)/.exec(await connection.closed())?.[1] ?? '';
        if (current === me) { current = undefined; onClosed(why); }
      })();
    },
    send(text: string) {
      const s = current?.stream;
      if (!s) return Promise.reject(new Error('Not connected'));
      const sent = last.then(() => s.send.writeAll(pack(text)));
      last = sent.catch(() => {});
      return sent;
    },
    raw: (text: string) => pipe.send(text),
    close() { const c = current; current = undefined; c?.connection.close(0n, Buffer.from('quit')); },
    onText(l: typeof onText) { onText = l; },
    onClosed(l: typeof onClosed) { onClosed = l; },
    quit: async () => { pipe.close(); await endpoint.close(); },
  };
  return pipe;
}
