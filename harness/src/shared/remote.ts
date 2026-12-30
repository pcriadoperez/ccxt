/** What the desktop and the phone say to each other. iroh encrypts it end to end and proves who is on the other side. */
export const PROTOCOL = 1;
export const ALPN = 'ccxt-app/remote/1';

export interface Hello { protocol: number; name: string; code?: string }
export interface Welcome { protocol: number; version: string; computer: string; ticket: string }

export type FromPhone = { hello: Hello } | { id: number; method: string; args?: unknown; panel?: string } | { ping: number };
export type ToPhone = { welcome: Welcome } | { id: number; result?: unknown; error?: string } | { event: string; payload: unknown } | { pong: number };

/** Why the desktop hung up. The phone turns these into words. */
export type Goodbye = 'unknown' | 'code' | 'version' | 'busy' | 'quit';

export const PING_MS = 5000;
/** A computer that says nothing for this long is asleep or out of reach. */
export const SILENT_MS = 13_000;
/** Real pictures and PDFs fit. A phone that has not been let in yet may send far less. */
export const MAX_FRAME = 40_000_000;
export const MAX_HELLO = 2000;

/** The text in the QR code: how to reach this computer, its identity, and a secret that works once. */
export const pairText = (ticket: string, code: string) => `ccxt-app:${PROTOCOL}:${ticket}:${code}`;

export function readPairText(text: string) {
  const m = /^ccxt-app:(\d+):([a-z0-9]{20,400}):([0-9a-f]{32})$/.exec(text.trim());
  if (!m) throw new Error('This is not a code from the desktop app. Open Settings, Phone there and scan the code it shows.');
  if (Number(m[1]) !== PROTOCOL) throw new Error('The desktop app and this app are from different versions. Update both, then try again.');
  return { ticket: m[2], code: m[3] };
}

export interface PairedPhone { id: string; name: string; added: number; lastSeen: number }

/** Saved with the settings. The key of this computer is a secret and lives in the vault. */
export interface RemoteSettings { phones: PairedPhone[]; keepAwake: boolean }

export interface PhonesView {
  status: 'off' | 'starting' | 'ready' | 'problem';
  /** The introduction service answered, so phones can find this computer from outside. */
  reachable: boolean;
  error?: string;
  pairing?: { text: string; expires: number };
  online: Record<string, { direct: boolean }>;
}
