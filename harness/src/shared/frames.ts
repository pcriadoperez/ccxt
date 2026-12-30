import zlib from 'node:zlib';

/** Each message is a length, a flag that says whether it is packed, and JSON text. The phone app does the same in Swift. */
export function pack(text: string): Buffer {
  const raw = Buffer.from(text);
  const small = raw.length > 600 ? zlib.deflateRawSync(raw, { level: 3 }) : undefined;
  const body = small ?? raw;
  const head = Buffer.alloc(5);
  head.writeUInt32BE(body.length);
  head[4] = small ? 1 : 0;
  return Buffer.concat([head, body]);
}

export interface Source { readExact(size: number): Promise<Uint8Array> }

export async function unpack(from: Source, max: number): Promise<string> {
  const head = Buffer.from(await from.readExact(5));
  const size = head.readUInt32BE(0);
  if (size > max) throw new Error('A message was too large');
  const body = size ? await from.readExact(size) : Buffer.alloc(0);
  // The limit also holds after unpacking, so a small message cannot fill the memory.
  return (head[4] ? zlib.inflateRawSync(body, { maxOutputLength: max }) : Buffer.from(body)).toString('utf8');
}
