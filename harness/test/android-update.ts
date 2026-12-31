// Turns an old version of the Android app into a new one, in a running emulator: npm run test:android-update.
// `build` as an argument only builds the two versions, which GitHub does before it starts the emulator.
// It has its own signing key, release key and feed, so it never reaches the real update channel. It removes the app first.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const root = path.join(import.meta.dirname, '..');
const work = path.join(root, 'android/build/update');
const shots = process.env.SHOTS ?? path.join(root, 'android/build/shots');
const id = 'com.ccxt.phone';
const PORT = 38917;
const base = `http://127.0.0.1:${PORT}`;
const at = (name: string) => path.join(work, name);

function build() {
  fs.rmSync(work, { recursive: true, force: true });
  fs.mkdirSync(work, { recursive: true });
  const pass = ['-keystore', at('test.keystore'), '-storepass', 'android', '-alias', 'androiddebugkey'];
  execFileSync('keytool', ['-genkeypair', ...pass, '-keypass', 'android', '-keyalg', 'RSA', '-keysize', '2048', '-validity', '10000', '-dname', 'CN=Update test'], { stdio: 'pipe' });
  const certificate = execFileSync('keytool', ['-exportcert', ...pass], { stdio: 'pipe' });
  const { privateKey, publicKey } = crypto.generateKeyPairSync('ed25519');
  fs.writeFileSync(at('release-key.pem'), privateKey.export({ format: 'pem', type: 'pkcs8' }));
  fs.writeFileSync(at('release.json'), JSON.stringify({ feed: `${base}/latest.json`, publicKey: publicKey.export({ format: 'der', type: 'spki' }).toString('base64'), androidCertificate: crypto.createHash('sha256').update(certificate).digest('hex'), usage: null }));
  const made = path.join(root, 'android/app/build/outputs/apk/release/app-release.apk');
  const real = fs.existsSync(made) && fs.readFileSync(made); // the other tests want the app as it is released
  for (const version of ['0.1.0', '0.2.0']) {
    execFileSync('gradle', [...(process.env.GRADLE_ARGS?.split(' ') ?? []), '-p', 'android', 'assembleRelease', '-q'], { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, RELEASE_VERSION: version, RELEASE_CONFIG: at('release.json'), CCXT_KEYSTORE: at('test.keystore') } });
    fs.copyFileSync(made, at(`${version}.apk`));
  }
  if (real) fs.writeFileSync(made, real);
}
if (process.argv[2] === 'build') { build(); process.exit(0); }
if (!fs.existsSync(at('0.2.0.apk'))) build();

const adb = (...args: string[]) => execFileSync('adb', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 1e9 });
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const until = async (look: () => unknown, what: string, ms = 60_000) => { const end = Date.now() + ms; while (!look()) { if (Date.now() > end) throw new Error(`never happened: ${what}`); await wait(300); } };
fs.mkdirSync(shots, { recursive: true });
const shot = (name: string) => fs.writeFileSync(path.join(shots, `update-${name}.png`), execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1e9 }));
/** Everything on the screen now, as text and places. */
const screen = () => {
  try {
    adb('shell', 'rm', '-f', '/sdcard/ui.xml');
    adb('shell', 'uiautomator', 'dump', '/sdcard/ui.xml');
    return adb('shell', 'cat', '/sdcard/ui.xml').match(/<node [^>]*>/g) ?? [];
  } catch { return []; }
};
const find = (text: RegExp) => {
  const box = screen().filter((n) => [n.match(/ text="([^"]*)"/)?.[1], n.match(/content-desc="([^"]*)"/)?.[1]].some((t) => t && text.test(t))).pop()?.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)?.slice(1).map(Number);
  return box && [(box[0] + box[2]) / 2, (box[1] + box[3]) / 2].map((v) => String(Math.round(v)));
};
const see = async (text: RegExp, ms = 60_000) => { let place: string[] | undefined; await until(() => { const stuck = find(/^Close app$/); if (stuck) adb('shell', 'input', 'tap', ...stuck); return (place = find(text)); }, `${text} on the screen`, ms); return place!; };
const tap = async (text: RegExp) => { let last = await see(text); for (;;) { await wait(400); const now = await see(text); if (String(now) === String(last)) break; last = now; } adb('shell', 'input', 'tap', ...last); };
const version = () => adb('shell', 'dumpsys', 'package', id).match(/versionName=(\S+)/)?.[1];
const start = () => { adb('shell', 'am', 'force-stop', id); adb('shell', 'am', 'start', '-W', '-n', `${id}/.Main`); };

let feed = '';
let file: Uint8Array = Buffer.alloc(0);
let asked = 0;
let downloads = 0;
const server = http.createServer((req, res) => {
  if (req.url === '/latest.json') { asked++; return void res.end(feed); }
  downloads++;
  res.end(file);
});
await new Promise<void>((r) => server.listen(PORT, '127.0.0.1', r));
const right = crypto.createPrivateKey(fs.readFileSync(at('release-key.pem')));
const next = fs.readFileSync(at('0.2.0.apk'));
const publish = (key: crypto.KeyObject, change: object = {}) => {
  const manifest = JSON.stringify({ version: '0.2.0', date: '', notes: 'A test version', page: base, files: { android: { url: `${base}/file`, sha256: crypto.createHash('sha256').update(next).digest('hex'), size: next.length, ...change } } });
  feed = JSON.stringify({ manifest, signature: crypto.sign(null, Buffer.from(manifest), key).toString('base64') });
};
let failed = false;
const step = async (name: string, work: () => Promise<unknown>) => { await work(); console.log(`ok    ${name}`); };
try {
  try { adb('uninstall', id); } catch { /* it was not there */ }
  adb('install', at('0.1.0.apk'));
  adb('reverse', `tcp:${PORT}`, `tcp:${PORT}`);
  // On a phone the person allows this once, on a page that Android opens.
  adb('shell', 'appops', 'set', id, 'REQUEST_INSTALL_PACKAGES', 'allow');
  await step('a version signed with another key is not offered', async () => {
    publish(crypto.generateKeyPairSync('ed25519').privateKey);
    start();
    await see(/^Scan the code$/);
    await until(() => asked > 0, 'the app looking for a new version');
    await wait(3000);
    assert.equal(find(/^Update to/), undefined);
  });
  await step('a damaged download is thrown away', async () => {
    publish(right);
    file = Buffer.from(next);
    file[next.length >> 1] ^= 1;
    start();
    await tap(/^Update to 0\.2\.0$/);
    await see(/does not match its fingerprint/);
    shot('1-damaged');
    assert.equal(version(), '0.1.0');
  });
  await step('a file from another site is refused', async () => {
    const before = downloads;
    publish(right, { url: 'http://localhost:1/file' });
    start();
    await tap(/^Update to 0\.2\.0$/);
    await see(/points to another site/);
    assert.equal(downloads, before);
  });
  await step('saying no keeps the old version and the offer', async () => {
    publish(right);
    file = next;
    start();
    shot('2-offered');
    await tap(/^Update to 0\.2\.0$/);
    await see(/^Update$/, 120_000);
    shot('3-android-asks');
    await tap(/^Cancel$/i);
    await see(/^Update to 0\.2\.0$/);
    assert.equal(version(), '0.1.0');
  });
  await step('saying yes installs the new version, which is then the newest', async () => {
    const before = downloads;
    await tap(/^Update to 0\.2\.0$/);
    await tap(/^Update$/);
    await until(() => version() === '0.2.0', 'the new version', 120_000);
    assert.equal(downloads, before, 'a checked download is used again');
    // Android says the new version is there a moment before it ends the old one, and would end a copy opened in between.
    await until(() => { try { return !adb('shell', 'pidof', id).trim(); } catch { return true; } }, 'the old version ending');
    await wait(3000);
    const looked = asked;
    start();
    await see(/^Scan the code$/);
    await until(() => asked > looked, 'the new version looking too');
    await wait(3000);
    assert.equal(find(/^Update to/), undefined);
    shot('4-new-version');
  });
} catch (e) {
  failed = true;
  console.error(e);
  try { shot('failed'); console.error(screen().map((n) => n.match(/ text="([^"]+)"/)?.[1]).filter(Boolean).join(' | ')); console.error(adb('logcat', '-d', '-t', '20000').split('\n').filter((l) => /CONSOLE|[EF] AndroidRuntime|com\.ccxt|PackageInstaller/.test(l)).slice(-60).join('\n')); } catch { /* the phone is gone */ }
}
server.close();
process.exit(failed ? 1 : 0);
