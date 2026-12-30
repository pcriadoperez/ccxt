/** Some exchanges repeat the signed request in an error. Nothing leaves the engine with a key in it, to the window or to a phone. */
const hidden = new Set<string>();

export function learn(value: unknown) {
  if (value && typeof value === 'object') for (const v of Object.values(value)) typeof v === 'string' ? v.length > 6 && hidden.add(JSON.stringify(v).slice(1, -1)) : learn(v);
}

/** Works on JSON text. */
export function redact(json: string) {
  for (const h of hidden) json = json.split(h).join('[hidden]');
  return json;
}

export const clean = (message: unknown) => (hidden.size ? JSON.parse(redact(JSON.stringify(message))) : message);
