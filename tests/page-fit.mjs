// Does the dashboard fit a phone from its first opening? Real layout needs a real
// browser, so this drives Edge without a window, against the demo dashboard:
//   cargo build --release --example dashboard
//   node tests/page-fit.mjs target/release/examples/dashboard.exe
// This PC only, with made-up sound. Both programs are stopped at the end.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PORT = 47990, DEBUG = 47991;
const EDGE = process.env.BROWSER_EXE || 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
const nap = ms => new Promise(r => setTimeout(r, ms));
const until = async (what, get) => {
  for (let i = 0; i < 80; i++) { try { const v = await get(); if (v) return v; } catch {} await nap(100); }
  throw new Error('waited too long for ' + what);
};
const profile = mkdtempSync(join(tmpdir(), 'sir-audio-fit-'));
const demo = spawn(process.argv[2] || 'target/release/examples/dashboard.exe', [String(PORT), '4', '0'], { stdio: ['ignore', 'pipe', 'ignore'] });
const edge = spawn(EDGE, ['--headless=new', '--remote-debugging-port=' + DEBUG, '--user-data-dir=' + profile, '--no-first-run', '--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding', 'about:blank'], { stdio: 'ignore' });
let failed = 0, ws;
try {
  let said = '';
  demo.stdout.on('data', d => said += d);
  const link = await until('the demo', () => /http\S+/.exec(said)?.[0]);
  const tab = await until('the browser', async () => (await (await fetch(`http://127.0.0.1:${DEBUG}/json`)).json()).find(t => t.type === 'page'));
  ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise(r => ws.onopen = r);
  let n = 0;
  const open = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data); open.get(m.id)?.(m.result ?? m); open.delete(m.id); };
  const call = (method, params = {}) => new Promise(r => { open.set(++n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  const js = async expression => {
    const r = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
    return r.result.value;
  };
  const size = async (width, height) => { await call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: true }); await nap(300); };
  const ready = async () => { await until('the page', () => js(`typeof state !== 'undefined' && !!state && tiles.length > 0`)); await nap(300); };
  // Leaving first makes it a new page, also where only the part after # differs.
  const load = async () => { await call('Page.navigate', { url: 'about:blank' }); await nap(100); await call('Page.navigate', { url: link }); await ready(); };
  // How far it scrolls, and how high the first tile and the bar are.
  const look = () => js(`[main.scrollHeight - main.clientHeight, tiles[0].box.offsetHeight, bar.offsetHeight].join(' ')`);
  const settled = async () => { await js(`header(); measure(); build(); 0`); await nap(200); return look(); };
  const check = (what, got, want) => { const ok = got === want; if (!ok) failed++; console.log(`${ok ? 'ok    ' : 'FAILED'} ${what}: ${got}${ok ? '' : ', should be ' + want}`); };

  // A window that nobody sees counts as hidden after a while, and then draws nothing.
  await call('Emulation.setFocusEmulationEnabled', { enabled: true });
  await call('Page.bringToFront');
  const phones = [[320, 568], [360, 640], [360, 740], [375, 667], [390, 800], [412, 915], [430, 932], [768, 1024]];
  await size(390, 800);
  await load();
  for (const own of [false, true]) {
    if (own) await js(`putPage({ name: 'Gaming', made: 'gaming', fill: true, tiles: [] }, { home: true }); setMode('basic'); 0`);
    await nap(900);
    for (const [w, h] of phones) {
      const name = `${own ? 'own page' : 'standard'} ${w}x${h}`;
      await size(w, h);
      await load();
      const first = await look(), want = await settled();
      check(name + ' first', first, want);
      await call('Page.reload'); await nap(300); await ready();
      check(name + ' reload', await look(), want);
      await js(`setMode('advanced'); 0`); await nap(200);
      await js(`setMode('basic'); 0`); await nap(200);
      check(name + ' Advanced and back', await look(), want);
      await size(h, w); const side = await look();
      check(name + ' on its side', side, await settled());
      await size(w, h);
      check(name + ' turned back', await look(), want);
      // The rows can't get smaller than a finger needs, so only taller phones have to fit it all.
      if (h >= 660) check(name + ' scrolls by', want.split(' ')[0], '0');
    }
  }
  // Where the pages have a line of their own, the bar is higher.
  await size(360, 740);
  await js(`setMode('advanced'); go('tiles'); 0`); await nap(300);
  const pages = await look();
  check('My pages 360x740', pages, await settled());
} catch (e) { failed++; console.log('FAILED', e.message); }
ws?.close();
for (const p of [edge, demo]) { p.kill(); }
await nap(700);
try { rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch {}
console.log(failed ? failed + ' failed' : 'all ok');
process.exit(failed ? 1 : 0);
