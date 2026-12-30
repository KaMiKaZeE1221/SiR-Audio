'use strict';
// The dashboard. Everything that comes from the PC goes into the page as text,
// never as markup.

const $ = s => document.querySelector(s);
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const bar = $('#bar'), main = $('#page'), side = $('#side');

/** el('button.key', {onclick}, children…) */
function el(what, props, ...kids) {
  const [tag, ...classes] = what.split('.');
  const e = document.createElement(tag || 'div');
  e.className = classes.join(' ');
  for (const [k, v] of Object.entries(props || {})) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'c') e.style.setProperty('--c', v);
    else if (v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...kids.flat(9).filter(k => k != null));
  return e;
}

let hello = null, state = null, viewer = false, ws = null;
let layout = null, page = 0, editing = null, tiles = [];
/** Advanced mode: the open section, '' for the list of them on a phone. */
let at = '', wide = false, dual = false;
/** Basic mode: '' for the first page, 'sounds' or 'voices' if this device shows
 *  them, or 'p1' and so on for another page of one's own. */
let tab = '';
const where = () => simple() ? tab : at;
/** In the mixer: '' for what you hear, 's:' for the stream. */
let ear = '';
/** All settings, by channel, 'mic' and 'app', and what shows them. */
let det = {}, parts = [], nav = null, revision = 0;
function refresh() {
  tiles.forEach(t => t.update());
  parts.forEach(p => p());
  updateMinis();
  if (nav) nav.update();
  const title = bar.querySelector('.title');
  if (title && !simple()) title.textContent = sectionName();
}

// ---------------------------------------------------------------- Icons

const SIGNS = ['add', 'close', 'check', 'down', 'left', 'right', 'power', 'undo'];
let signs = new Set();
function draw(i, glyph) {
  if (i.dataset.g === glyph) return i;
  i.dataset.g = i.textContent = glyph;
  i.classList.toggle('sign', signs.has(glyph));
  return i;
}
const icon = glyph => draw(el('i.i', { 'aria-hidden': 'true' }), glyph || '');
const sign = name => icon(hello.glyphs[name]);

// ---------------------------------------------------------------- Connection

let wait = 400, heard = 0, timer = 0;

function send(m) {
  if (ws && ws.readyState === 1) ws.send(JSON.stringify(m));
}

async function connect() {
  clearTimeout(timer);
  if (ws) return;
  let paired;
  try {
    const stop = new AbortController();
    const late = setTimeout(() => stop.abort(), 4000);
    paired = (await (await fetch('/me', { cache: 'no-store', signal: stop.signal })).json()).paired;
    clearTimeout(late);
  } catch { return again(); }
  if (!paired) return askToPair(hello ? 'This device was removed on the PC. Pair it again to use it.' : '');
  if (ws) return;
  const line = ws = new WebSocket(`ws://${location.host}/live`);
  heard = Date.now();
  line.onmessage = e => { if (ws === line) { heard = Date.now(); hear(JSON.parse(e.data)); } };
  line.onclose = () => { if (ws === line) { ws = null; again(); } };
}

function again() {
  if (hello) { document.body.classList.add('lost'); note('Connecting to the PC…', 0); }
  else if (!main.firstChild) main.append(el('div.pair', {}, el('p', {}, 'Connecting to the PC…')));
  clearTimeout(timer);
  timer = setTimeout(connect, wait);
  wait = Math.min(wait * 1.7, 5000);
}

function drop() {
  const old = ws;
  ws = null;
  if (old) { old.onclose = null; old.close(); }
}

setInterval(() => { if (ws && Date.now() - heard > 4000) { drop(); again(); } }, 1000);
addEventListener('visibilitychange', () => {
  if (document.hidden) return;
  if (ws && Date.now() - heard > 2000) drop();
  if (!ws && !$('.pair form')) { wait = 400; connect(); }
  stayAwake();
});
addEventListener('online', () => { if (!ws && !$('.pair form')) connect(); });

function hear(m) {
  if (m.t === 'm') { gateLevel(m.gate); showPlaying(m.p); return meters(m.v); }
  if (m.t === 'hello') {
    // The app was updated: so is this page.
    if (hello && hello.version !== m.version) return location.reload();
    hello = m;
    signs = new Set(SIGNS.map(s => m.glyphs[s]));
    viewer = m.view;
    // What is being edited here isn't thrown away by a short interruption.
    if (!editing) layout = clean(m.layout);
    return;
  }
  if (m.t === 'you') { viewer = m.view; letGo(); hello.name = m.name; if (viewer) closeSheet(); header(); return refresh(); }
  if (m.t === 'no') { held.clear(); note(m.why, 5000); return refresh(); }
  if (m.t === 'part') {
    const turned = det[m.id] && det[m.id].wide !== m.v.wide;
    det[m.id] = m.v;
    if (m.id === 'sounds' || m.id === 'voices') { m.v.rev = ++revision; if (state) { newThings(); waiting || stale() ? build() : refresh(); } return; }
    if (m.id === 'layouts') { if (galleryOpen) gallery(); return; }
    if (!state) return;
    if (turned && m.id === at) return build();
    if (waiting) return build();
    if (m.id === 'app' || m.id === at) parts.forEach(p => p());
    return;
  }
  if (m.t === 'state') {
    const first = !state, before = first ? '' : shape();
    const looks = first ? '' : JSON.stringify(state.looks);
    state = m;
    if (first || document.body.classList.contains('lost') || $('.pair')) {
      document.body.classList.remove('lost');
      wait = 400;
      quiet();
      // The bar shows a channel's name in its colours, so those come first.
      skin();
      header();
      build();
      if (first) emptyHome();
    } else {
      if (looks !== JSON.stringify(m.looks)) { skin(); }
      if (before !== shape()) { header(); measure(); build(); greet(); }
    }
    refresh();
  }
}

/** What decides which tiles there are, as long as no own pages were made. */
const shape = () => state.order.join() + state.channels.map(c => c.side || '').join() + state.stream;

// ---------------------------------------------------------------- Pairing

function guessName() {
  const u = navigator.userAgent;
  if (/iPad/.test(u) || (/Macintosh/.test(u) && navigator.maxTouchPoints > 1)) return 'iPad';
  if (/iPhone/.test(u)) return 'iPhone';
  if (/Android/.test(u)) return /Mobile/.test(u) ? 'Android phone' : 'Android tablet';
  return 'Browser';
}

async function pair(code, name) {
  const r = await fetch('/pair', { method: 'POST', body: JSON.stringify({ code, name }) });
  if (r.ok) return '';
  const why = (await r.json().catch(() => ({}))).why;
  return {
    wrong: "That code isn't right.",
    closed: 'That code no longer works. Press “Pair a device” on the PC for a new one.',
    full: 'Too many devices are paired. Remove one on the PC first.',
  }[why] || "That didn't work. Please try again.";
}

function askToPair(text) {
  drop();
  clearTimeout(timer);
  closeSheet();
  quiet();
  hello = state = editing = nav = null;
  tiles = [];
  parts = [];
  det = {};
  side.hidden = true;
  document.body.classList.remove('lost', 'edit', 'viewer');
  bar.hidden = true;
  const bad = el('div.bad', { role: 'alert' }, text);
  const code = el('input.code', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', maxlength: 7, placeholder: '000000', 'aria-label': 'Code' });
  const name = el('input', { type: 'text', maxlength: 40, value: guessName(), 'aria-label': 'Name for this device' });
  const go = el('button.do.main', { type: 'submit' }, 'Pair');
  const submit = async e => {
    e.preventDefault();
    const digits = code.value.replace(/\D/g, '');
    if (digits.length !== 6) { bad.textContent = 'The code has six digits.'; return; }
    go.disabled = true;
    try {
      const why = await pair(digits, name.value);
      if (!why) { main.replaceChildren(); return connect(); }
      bad.textContent = why;
      code.value = '';
    } catch { bad.textContent = "The PC can't be reached."; }
    go.disabled = false;
  };
  main.replaceChildren(el('div.pair', {},
    el('img', { src: '/icon.png', alt: '' }),
    el('h1', {}, 'SiR Audio'),
    el('p', {}, 'On the PC, open Settings, Dashboard and press “Pair a device”. Then type the code here.'),
    el('form', { onsubmit: submit }, code, name, go), bad));
}

async function begin() {
  const key = /^#k=([0-9a-f]{32})$/.exec(location.hash);
  // The secret doesn't stay in the address or the history.
  if (location.hash) history.replaceState(null, '', '/');
  if (key) {
    try {
      const me = await (await fetch('/me', { cache: 'no-store' })).json();
      if (!me.paired) {
        const why = await pair(key[1], guessName());
        if (why) return askToPair(why);
      }
    } catch { /* connect() tries again */ }
  }
  connect();
}

// ---------------------------------------------------------------- Looks

const rgb = c => `rgb(${c.map(Number).join()})`;
function light(c) {
  const v = typeof c === 'string' ? [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)) : c;
  const l = v.map(x => (x /= 255) <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4);
  return .2126 * l[0] + .7152 * l[1] + .0722 * l[2];
}
const inkOn = c => light(c) > .24 ? '#0c0e12' : '#ffffff';

/** The device's own choices, and the app's for the rest. */
function looks() {
  const own = layout.look, app = state.looks;
  const pick = k => own[k] === 'app' ? app[k] : own[k];
  return { theme: pick('theme'), style: pick('style'), icons: pick('icons'), bars: pick('bars'), accent: own.accent === 'app' ? app.accent : own.accent };
}

let palette = {};
function skin() {
  const l = looks();
  const theme = hello.themes.find(t => t.id === l.theme) || hello.themes[0];
  const style = hello.styles.find(s => s.id === l.style) || hello.styles[0];
  palette = { ...theme.styles[style.id] };
  if (l.accent) palette.accent = '#' + l.accent.map(v => v.toString(16).padStart(2, '0')).join('');
  const root = document.documentElement.style;
  for (const [k, v] of Object.entries(palette)) if (typeof v === 'string') root.setProperty('--' + k, v);
  root.setProperty('--ink', inkOn(palette.accent));
  root.setProperty('--on-mute', inkOn(palette.mute));
  root.setProperty('--small', style.small + 'px');
  root.setProperty('--big', style.big + 'px');
  const [icons, mark, sig] = {
    Outline: ['Regular', 'Filled', 'Regular'], TwoTone: ['Regular', 'Regular', 'Regular'], Filled: ['Filled', 'Filled', 'Heavy'],
    Bold: ['Heavy', 'Heavy', 'Heavy'], Fine: ['Fine', 'Fine', 'Fine'],
  }[l.icons] || ['Regular', 'Filled', 'Regular'];
  root.setProperty('--icons', icons);
  root.setProperty('--mark', mark);
  root.setProperty('--signs', sig);
  document.body.classList.toggle('two', l.icons === 'TwoTone');
  document.body.className = document.body.className.replace(/\s*bars-\w+/g, '') + ' bars-' + l.bars;
  $('meta[name=theme-color]').content = palette.back;
  document.documentElement.style.colorScheme = light(palette.back) > .3 ? 'light' : 'dark';
  measure();
}

/** How many cells fit. A strip four cells high also fits a phone on its side. */
let cols = 4, row = 84, lying = true;
/** The same for pages that don't have a grid of their own. */
let across = 4, cell = 84;
let room = 0, high = 0;
function gridFor(width) {
  const size = { small: .8, normal: 1, large: 1.3 }[layout ? layout.look.size : 'normal'], w = width - 16;
  const n = clamp(Math.round(w / (92 * size)), w < 340 ? 3 : 4, BROAD);
  return [n, clamp(Math.min(w / n, (innerHeight - 96) / 4), 62, 130)];
}
function measure() {
  room = main.clientWidth;
  high = main.clientHeight;
  // Turning the screen can change what is shown as well as how much fits.
  const other = state && !editing && look();
  if (state && flat()) { measurePlain(); if (other) build(); return; }
  [across, cell] = gridFor(room);
  cols = across;
  row = cell;
  const root = document.documentElement.style;
  root.setProperty('--cols', cols);
  root.setProperty('--row', row + 'px');
  fitGrid(state && here());
  if (other || stale()) return build();
  if (editing) arrange(); else for (const t of tiles) place(t.box, t.spec);
}
function measurePlain() {
  // In Advanced mode there is more below, and that should show.
  const w = main.clientWidth - 16, h = main.clientHeight - (simple() ? 22 : state.stream ? 118 : 66);
  const count = strips().length, turned = lying;
  lying = w < 560;
  // Strips side by side if they fit, in rows of the same length if not.
  const most = Math.max(1, Math.floor((w + 8) / (simple() ? 96 : 86))), lines = Math.ceil(count / most);
  cols = lying ? 4 : Math.ceil(count / lines);
  row = lying ? clamp((h + 8) / (count + 1) - 8, 76, 128) : clamp((h - 32) / 5, 50, 150);
  const root = document.documentElement.style;
  root.setProperty('--cols', cols);
  root.setProperty('--row', row + 'px');
  if (turned !== lying && tiles.length) return build();
  // What is still shown may be a page of someone's own, which keeps its widths.
  if (tiles.plain) for (const t of tiles) { if (t.spec.kind !== 'strip') t.spec.w = cols; place(t.box, t.spec); }
}
let resizing = 0;
addEventListener('resize', () => { cancelAnimationFrame(resizing); resizing = requestAnimationFrame(() => { if (state) { measure(); tiles.forEach(t => t.fit && t.fit()); if (galleryOpen) gallery(); else showMinis(); } }); });

// ---------------------------------------------------------------- Pages and tiles, as saved

const KINDS = {
  strip: { name: 'Channel strip', about: 'Tall fader with mute and level', glyph: 'mixer', of: 'fader', w: 1, h: 4 },
  slider: { name: 'Slider', about: 'Volume from side to side', glyph: 'sound', of: 'fader', w: 4, h: 1 },
  mute: { name: 'Mute button', about: 'One large button', glyph: 'muted', of: 'fader', w: 2, h: 1 },
  mix: { name: 'ChatMix', about: 'Balance between game and chat', glyph: 'mix', w: 4, h: 1 },
  meter: { name: 'Level meter', about: 'Only shows, changes nothing', glyph: 'bars', of: 'meter', w: 1, h: 2 },
  preset: { name: 'Equalizer preset', about: 'Opens the list of presets', glyph: 'eq', of: 'sound', w: 2, h: 1 },
  noise: { name: 'Noise cancellation', about: 'Light to Aggressive, for your mic', glyph: 'denoise', w: 4, h: 1 },
  fx: { name: 'Effect switch', about: 'Noise gate, compressor and others', glyph: 'gate', of: 'sound', w: 2, h: 1 },
  power: { name: 'Mixer on and off', about: 'Asks before it turns off', glyph: 'power', w: 2, h: 1 },
  label: { name: 'Heading', about: 'Your own words', glyph: 'text', w: 4, h: 1 },
  sound: { name: 'Sound', about: 'Plays one sound of the soundboard', glyph: 'play', num: 'sound', w: 2, h: 1 },
  board: { name: 'Board', about: 'All sounds of one board', glyph: 'board', num: 'board', w: 4, h: 3 },
  stop: { name: 'Stop all sounds', about: 'One button for silence', glyph: 'stop', w: 2, h: 1 },
  voice: { name: 'Voice', about: 'Puts one voice on your mic, or takes it off', glyph: 'changer', num: 'voice', w: 2, h: 1 },
  changer: { name: 'Voice changer on and off', about: 'Shows the voice that is on', glyph: 'changer', w: 2, h: 1 },
  space: { name: 'Empty space', about: 'Keeps tiles apart', glyph: 'size', w: 1, h: 1 },
};
const EFFECTS = {
  denoise: ['Noise cancellation', 'denoise'], gate: ['Noise gate', 'gate'], compressor: ['Compressor', 'compressor'], smart: ['Smart volume', 'smart'],
  spatial: ['Spatial audio', 'spatial'], background: ['Background noise', 'background'], impact: ['Impact noise', 'impact'], sidetone: ['Hear yourself', 'sidetone'],
};
const MOST = { pages: 12, tiles: 80 }, BROAD = 24, HIGH = 12;
/** The smallest that still works with a finger: a slider needs two cells one way. */
function least(kind, w, h) {
  w = Math.max(1, w);
  h = Math.max(1, h);
  if (['strip', 'slider', 'mix'].includes(kind) && w < 2 && h < 2) kind === 'strip' ? h = 2 : w = 2;
  return { w, h };
}

const text = (v, most, or) => typeof v === 'string' && v.trim() ? v.slice(0, most) : or;
const whole = (v, a, b, or) => Number.isFinite(v) ? clamp(Math.round(v), a, b) : or;
const target = v => typeof v === 'string' && /^(s:)?(master|mic|[cv]\d{1,9})$/.test(v) ? v : 'master';

/** Makes a sound layout out of anything, be it saved, imported or broken. */
function clean(v) {
  v = v && typeof v === 'object' ? v : {};
  const l = v.look && typeof v.look === 'object' ? v.look : {};
  const one = (x, list) => list.some(i => i.id === x) ? x : 'app';
  const colour = Array.isArray(l.accent) && l.accent.length === 3 ? l.accent.map(x => whole(x, 0, 255, 0)) : l.accent === null ? null : 'app';
  return {
    v: 1,
    // Devices from before there was a choice keep what they had.
    mode: v.mode === 'basic' ? 'basic' : 'advanced',
    look: {
      theme: one(l.theme, hello.themes), style: one(l.style, hello.styles), icons: one(l.icons, hello.sets), bars: one(l.bars, hello.bars),
      accent: colour, size: ['small', 'large'].includes(l.size) ? l.size : 'normal', awake: l.awake !== false,
    },
    // Off until someone wants them: Basic stays basic.
    basic: {
      sounds: !!(v.basic && v.basic.sounds === true), voices: !!(v.basic && v.basic.voices === true), tabs: !!(v.basic && v.basic.tabs === true),
      // The page of one's own that Basic shows. By name as long as none was changed.
      page: v.basic && v.basic.page && typeof v.basic.page === 'object' ? { i: whole(v.basic.page.i, 0, MOST.pages - 1, 0), name: text(v.basic.page.name, 24, '') } : null,
    },
    // Whether the soundboard and the voice changer show their settings too.
    more: { sounds: !!(v.more && v.more.sounds === true), voices: !!(v.more && v.more.voices === true) },
    held: v.held === true,
    pages: Array.isArray(v.pages) && v.pages.length ? v.pages.slice(0, MOST.pages).map((p, i) => ({
      name: text(p && p.name, 24, 'Page ' + (i + 1)),
      // Ready-made and not changed; fills the screen; and made for how many columns and rows.
      made: known(p && p.made), fill: p && p.fill === true || undefined, c: p && whole(p.c, 3, BROAD, undefined), r: p && whole(p.r, 3, 24, undefined),
      tiles: (p && Array.isArray(p.tiles) ? p.tiles : []).filter(t => t && Object.hasOwn(KINDS, t.kind)).slice(0, MOST.tiles).map(t => {
        const k = KINDS[t.kind], o = { kind: t.kind, w: whole(t.w, 1, BROAD, k.w), h: whole(t.h, 1, HIGH, k.h) };
        Object.assign(o, least(o.kind, o.w, o.h));
        if (k.of) o.of = target(t.of);
        if (k.num) o.num = whole(t.num, 0, 4294967295, 0);
        if (t.kind === 'voice') o.held = t.held === true;
        if (t.kind === 'fx') o.fx = Object.hasOwn(EFFECTS, t.fx) ? t.fx : 'denoise';
        if (t.kind === 'label') o.text = text(t.text, 40, 'Heading');
        return o;
      }),
    })) : null,
  };
}

/** The pages until someone makes their own. They follow the channels. */
function usual(every) {
  const t = (kind, more) => ({ kind, w: KINDS[kind].w, h: KINDS[kind].h, ...more });
  const all = state.order;
  const pages = [
    { name: 'Mixer', made: 'u:Mixer', tiles: [...all.map(of => t('strip', { of })), t('mix')] },
    { name: 'Mic', made: 'u:Mic', tiles: [t('slider', { of: 'mic' }), t('noise'), t('mute', { of: 'mic', h: 2 }), t('preset', { of: 'mic', h: 2 }),
      ...['gate', 'compressor', 'smart', 'sidetone'].map(fx => t('fx', { of: 'mic', fx }))] },
    { name: 'Presets', made: 'u:Presets', tiles: [...state.channels.map(c => t('preset', { of: c.id })), t('power')] },
  ];
  if (state.stream || every) pages.splice(1, 0, { name: 'Stream', made: 'u:Stream', tiles: all.map(of => t('strip', { of: 's:' + of })) });
  return pages;
}
const pages = () => flat() ? [plain()] : editing ? editing.pages : (layout.pages || usual()).map(live);

/** Which of one's own pages Basic shows, or -1 for the standard view. */
function home() {
  const p = layout.basic.page;
  if (!p) return -1;
  return layout.pages ? p.i < layout.pages.length ? p.i : -1 : usual().findIndex(u => u.name === p.name);
}
function setHome(i) {
  const all = layout.pages || usual();
  layout.basic = { ...layout.basic, page: all[i] ? { i, name: all[i].name } : null };
  save();
}
/** An empty page would leave nothing to use, so it doesn't count. */
const custom = () => { if (!simple()) return false; const i = home(); return i >= 0 && (layout.pages || usual())[i].tiles.length > 0; };
function emptyHome() {
  if (simple() && home() >= 0 && !custom()) note('Your Basic page is empty, so this is the standard view', 5000);
}
/** The tabs in Basic mode: what they are called and what they show. */
function basicTabs() {
  const own = custom(), all = own ? layout.pages || usual() : [], first = home();
  return [['', own ? all[first].name : 'Mixer'], ...own && layout.basic.tabs ? all.map((p, i) => ['p' + i, p.name]).filter((p, i) => i !== first) : [],
    ...layout.basic.sounds ? [['sounds', 'Sounds']] : [], ...layout.basic.voices ? [['voices', 'Voices']] : []];
}

/** Basic mode: volumes, mutes, ChatMix and mic, as large as they fit. */
const simple = () => !editing && !!layout && layout.mode === 'basic';
const flat = () => simple() ? !custom() : !editing && at === 'mixer';
/** Whether the list fits beside the page. True if that has just changed. */
function look() {
  const now = !simple() && innerWidth >= 700, was = [wide, dual].join();
  wide = now;
  dual = now && innerWidth >= 960;
  if (wide && !at) at = 'mixer';
  return was !== [wide, dual].join() && tiles.length + parts.length > 0;
}
/** What the mixer shows. In Basic mode only a few added mics, to stay simple. */
function strips() {
  const n = state.channels.length + state.mics.length;
  return state.order.filter(id => id[0] !== 'v' || !simple() || n <= 6);
}
function plain() {
  const all = strips().map(id => (simple() || !state.stream ? '' : ear) + id);
  const tiles = all.map(of => lying ? { kind: 'slider', of, w: cols, h: 1 } : { kind: 'strip', of, w: 1, h: 4 });
  // Without a channel on each side there is nothing to balance.
  if ([-1, 1].every(s => state.channels.some(c => c.side === s))) tiles.push({ kind: 'mix', w: cols, h: 1 });
  return { name: 'Mixer', tiles };
}
/** From the soundboard or the voice changer, the other mode shows the same. */
function setMode(mode) {
  const same = [simple() ? tab : above() || at].find(k => k === 'sounds' || k === 'voices') || '';
  layout.mode = mode;
  if (mode === 'basic') { at = ''; tab = same; if (same) layout.basic = { ...layout.basic, [same]: true }; }
  else { tab = ''; at = same; if (same && innerWidth < 700) history.pushState({ inside: true }, ''); }
  page = 0;
  main.scrollTop = 0;
  save();
  skin();
  header();
  build();
  emptyHome();
}

function save() {
  send({ t: 'layout', v: layout });
}

// ---------------------------------------------------------------- What a tile controls

function find(id) {
  if (!id) return null;
  const stream = id.startsWith('s:'), name = stream ? id.slice(2) : id;
  const it = name === 'master' ? state.master : name === 'mic' ? state.mic : state[name[0] === 'v' ? 'mics' : 'channels'].find(c => c.id === name);
  if (!it) return null;
  const mic = name === 'mic' || name[0] === 'v';
  const own = name === 'master' ? palette.master : palette.mic;
  return {
    id, base: name, mic, fader: stream ? it.s : it.f, fx: it.fx || {}, preset: it.preset, icon: it.icon,
    raw: it.color, color: it.color ? rgb(it.color) : own, ink: inkOn(it.color || own),
    name: (name === 'master' ? 'Master' : name === 'mic' ? 'Mic' : it.name) + (stream ? ' (stream)' : ''),
    meter: id === 's:master' ? id : name, apps: it.apps || [],
  };
}

// While something is being moved here, and for a moment after, news from the PC
// about it is ignored: it would only be an echo of what this page sent.
const held = new Map();
function current(key, now) {
  const h = held.get(key);
  if (!h) return now;
  if (!h.down && Date.now() > h.until) { held.delete(key); return now; }
  return h.v;
}
function hold(key, v, down, make) {
  const h = held.get(key) || { sent: 0, timer: 0 };
  Object.assign(h, { v, down, until: Date.now() + 400 });
  held.set(key, h);
  clearTimeout(h.timer);
  const go = () => { h.sent = Date.now(); send(make(h.v)); };
  // Thirty a second is plenty, and the last one always gets through.
  if (!down || Date.now() - h.sent >= 33) go(); else h.timer = setTimeout(go, 33 - (Date.now() - h.sent));
  if (!down) setTimeout(() => refresh(), 450);
}

/** A slider that moves with the finger from where it is, and never jumps to it. */
function slide({ upright, label, get, set, reset }) {
  const box = el('div.fader', { role: 'slider', tabindex: 0, 'aria-label': label, 'aria-valuemin': 0, 'aria-valuemax': 100 }, el('div.track'), el('div.fill'), el('div.cap'));
  box.turn = up => {
    upright = up;
    box.classList.toggle('up', up);
    box.classList.toggle('flat', !up);
    box.setAttribute('aria-orientation', up ? 'vertical' : 'horizontal');
  };
  box.turn(!!upright);
  let grip = null, tapped = 0;
  box.addEventListener('pointerdown', e => {
    if (viewer || grip || e.button) return;
    // Without the capture (a pen that already left) it still works while over it.
    try { box.setPointerCapture(e.pointerId); } catch { /* fine */ }
    grip = { id: e.pointerId, at: upright ? e.clientY : e.clientX, from: get(), moved: false };
    box.classList.add('held');
  });
  box.addEventListener('pointermove', e => {
    if (!grip || e.pointerId !== grip.id) return;
    let d = (upright ? grip.at - e.clientY : e.clientX - grip.at);
    if (!grip.moved) {
      if (Math.abs(d) < 5) return;
      grip.moved = true;
      // Starts from here, so the first bit isn't a jump either.
      grip.at = upright ? e.clientY : e.clientX;
      d = 0;
    }
    const long = Math.max(60, upright ? box.clientHeight : box.clientWidth);
    set(clamp(grip.from + d / long, 0, 1), true);
  });
  const end = e => {
    if (!grip || e.pointerId !== grip.id) return;
    const { moved } = grip;
    grip = null;
    box.classList.remove('held');
    if (moved) return set(get(), false);
    if (e.type !== 'pointerup' || !reset) return;
    if (e.timeStamp - tapped < 350) reset();
    tapped = e.timeStamp;
  };
  for (const t of ['pointerup', 'pointercancel', 'lostpointercapture']) box.addEventListener(t, end);
  box.addEventListener('keydown', e => {
    const step = { ArrowUp: .02, ArrowRight: .02, ArrowDown: -.02, ArrowLeft: -.02, PageUp: .1, PageDown: -.1, Home: -1, End: 1 }[e.key];
    if (!step || viewer) return;
    e.preventDefault();
    set(clamp(get() + step, 0, 1), false);
  });
  return box;
}

function volume(spec, upright) {
  const key = 'level ' + spec.of;
  const get = () => current(key, find(spec.of).fader.v);
  const box = slide({ upright, label: `${find(spec.of).name} volume`, get, set: (v, down) => {
    v = Math.round(v * 1000) / 1000;
    hold(key, v, down, v => ({ t: 'level', id: spec.of, v }));
    refresh();
  } });
  const level = lamp(spec.of);
  box.append(level);
  return { box, update() {
    const v = get();
    box.style.setProperty('--v', v);
    box.setAttribute('aria-valuenow', Math.round(v * 100));
    return v;
  } };
}

function lamp(of, flat) {
  const e = el('div.level' + (flat ? '.flat' : ''), {}, el('i'), el('b'));
  e.dataset.meter = find(of).meter;
  return e;
}

/** Muting shows at once, and again as the PC says. */
const muted = of => current('mute ' + of, find(of).fader.m);
function toggle(key, now, make) {
  if (viewer) return;
  hold(key, !now, false, make);
  if (navigator.vibrate) navigator.vibrate(8);
  refresh();
}
const mute = of => toggle('mute ' + of, muted(of), v => ({ t: 'mute', id: of, v }));

function press(b, on, label) {
  b.classList.toggle('on', on);
  b.setAttribute('aria-pressed', on);
  if (label) b.setAttribute('aria-label', label);
}

const percent = v => Math.round(v * 100) + '%';

/** For each kind: builds the inside and returns how it is brought up to date. */
/** Whether a tile of this size has its slider upright. */
const tall = box => box.clientHeight >= 130 && (box.clientHeight > box.clientWidth * 1.15 || box.clientWidth < 150);

/** Volume, level and mute. The shape of the tile decides which way it lies; the
 *  style sheet decides what there is room for. */
function volumeTile(spec, box) {
  const f = volume(spec, false), num = el('div.num'), name = el('div.name'), i = icon();
  const sound = icon(), key = el('button.key', { onclick: () => mute(spec.of) }, sound);
  const inside = el('div.in.vol', {}, el('div.badge', {}, i), name, num, f.box, key);
  box.append(inside);
  return {
    fit() {
      const up = tall(box);
      inside.classList.toggle('strip', up);
      inside.classList.toggle('slider', !up);
      f.box.turn(up);
    },
    update(t) {
      const v = f.update(), off = muted(spec.of);
      inside.classList.toggle('off', off);
      draw(i, t.icon);
      num.textContent = off ? 'Muted' : percent(v);
      name.textContent = t.name;
      draw(sound, hello.glyphs[t.mic ? off ? 'micoff' : 'mic' : off ? 'muted' : 'sound']);
      press(key, off, `Mute ${t.name}`);
    },
  };
}

const MAKE = {
  strip: volumeTile,
  slider: volumeTile,
  mute(spec, box) {
    const b = big(box, () => mute(spec.of));
    return { fit: b.fit, update(t) {
      const off = muted(spec.of);
      b.set(t.mic ? hello.glyphs[off ? 'micoff' : 'mic'] : off ? hello.glyphs.muted : t.icon, t.name, off ? 'Muted' : 'On');
      b.e.classList.toggle('muted', off);
      b.e.setAttribute('aria-pressed', off);
      b.e.setAttribute('aria-label', `Mute ${t.name}`);
      if (!off) b.i.style.color = t.color; else b.i.style.color = '';
    } };
  },
  mix(spec, box) {
    const get = () => (current('mix', state.mix) + 1) / 2;
    const set = (v, down) => {
      let m = v * 2 - 1;
      if (Math.abs(m) < .04) m = 0;
      hold('mix', Math.round(m * 1000) / 1000, down, v => ({ t: 'mix', v }));
      refresh();
    };
    const f = slide({ label: 'ChatMix', get, set, reset: () => set(.5, false) });
    f.classList.add('mid');
    const a = el('span'), b = el('span'), centre = el('button', { onclick: () => !viewer && set(.5, false), 'aria-label': 'Back to the middle' });
    const inside = el('div.in.mix', {}, a, centre, b, f);
    a.className = 'low';
    b.className = 'high';
    box.append(inside);
    return { fit() { const up = tall(box); inside.classList.toggle('upright', up); f.turn(up); }, update() {
      const v = get(), m = v * 2 - 1;
      f.style.setProperty('--v', v);
      f.setAttribute('aria-valuenow', Math.round(v * 100));
      const side = s => state.channels.filter(c => c.side === s).map(c => c.name).join(', ');
      a.textContent = side(-1) || '–';
      b.textContent = side(1) || '–';
      centre.textContent = m ? Math.round(Math.abs(m) * 100) + '%' : 'ChatMix';
    } };
  },
  meter(spec, box) {
    const name = el('div.name'), inside = el('div.in.meter', {}, name);
    box.append(inside);
    let lying = null;
    return {
      fit() {
        const now = inside.clientWidth > inside.clientHeight * 1.2;
        if (now === lying) return;
        lying = now;
        inside.classList.toggle('lying', now);
        inside.querySelectorAll('.level').forEach(e => e.remove());
        const l = lamp(spec.of, now);
        now ? inside.append(l) : inside.prepend(l);
        gather();
      },
      update(t) { name.textContent = t.name; inside.classList.toggle('off', t.fader.m); },
    };
  },
  preset(spec, box) {
    const b = big(box, () => !viewer && presets(spec.of));
    return { fit: b.fit, update(t) { b.set(hello.glyphs.eq, t.preset || 'Flat', t.name); b.i.style.color = t.color; } };
  },
  noise(spec, box) {
    const choose = v => { if (!viewer) { hold('noise', v, false, v => ({ t: 'noise', v })); refresh(); } };
    const buttons = hello.noise.map(n => el('button', { onclick: () => choose(n) }, n));
    const sub = el('span.sub');
    const wide = el('div.in.noise', {}, el('div', {}, el('div.name', {}, 'Noise cancellation'), sub), el('div.seg', { role: 'group', 'aria-label': 'Noise cancellation' }, buttons));
    wide.firstChild.className = 'slider-top'; wide.dataset.g = hello.glyphs.denoise;
    const list = () => !viewer && choice('Noise cancellation', hello.noise.map(n => ({ label: n, glyph: hello.glyphs.denoise, on: n === state.mic.noise, go: () => choose(n) })));
    const small = big(box, list);
    box.append(wide);
    const now = () => current('noise', state.mic.noise);
    return {
      // Side by side, below each other, or one button that opens the list.
      fit() {
        const w = box.clientWidth, h = box.clientHeight, down = w < 300 && h >= 46 * buttons.length + 52, open = down || (w >= 300 && h >= 58);
        wide.classList.toggle('down', down);
        wide.hidden = !open;
        small.e.hidden = open;
        small.fit();
      },
      update() {
        const on = state.mic.fx.denoise || held.has('noise');
        const t = find('mic');
        box.style.setProperty('--c', t.color);
        box.style.setProperty('--ink-c', t.ink);
        buttons.forEach((b, i) => press(b, on && hello.noise[i] === now()));
        sub.textContent = on ? now() === 'Custom' ? 'Custom' : '' : 'Off';
        small.set(hello.glyphs.denoise, on ? now() : 'Off', 'Noise cancellation');
      },
    };
  },
  fx(spec, box) {
    const key = `fx ${spec.of} ${spec.fx}`;
    const now = () => current(key, !!find(spec.of).fx[spec.fx]);
    const b = big(box, () => toggle(key, now(), v => ({ t: 'fx', id: find(spec.of).base, k: spec.fx, v })));
    return { fit: b.fit, update(t) {
      const [name, glyph] = EFFECTS[spec.fx], there = spec.fx in t.fx;
      b.set(hello.glyphs[glyph], name, there ? `${t.name} · ${now() ? 'On' : 'Off'}` : `Not in ${t.name}`);
      press(b.e, there && now(), `${name}, ${t.name}`);
    } };
  },
  power(spec, box) {
    const b = big(box, () => {
      if (viewer) return;
      const run = v => hold('run', v, false, v => ({ t: 'run', v }));
      if (!state.run) { run(true); return refresh(); }
      choice('Turn the mixer off?', [
        { label: 'Turn it off', about: 'Your apps go back to playing as usual.', glyph: hello.glyphs.power, go: () => { run(false); refresh(); } },
        { label: 'Leave it on', glyph: hello.glyphs.close, go() {} },
      ]);
    });
    box.style.setProperty('--c', 'var(--live)');
    return { fit: b.fit, update() {
      const on = current('run', state.run);
      b.set(hello.glyphs.power, on ? 'Mixer on' : 'Mixer off', on && state.error ? state.error : on ? 'Tap to turn off' : 'Tap to turn on');
      press(b.e, on);
    } };
  },
  label(spec, box) {
    box.classList.add('bare');
    box.append(el('div.in.label', {}, el('div.name', {}, spec.text)));
    return { update() {} };
  },
  space(spec, box) {
    box.classList.add(editing ? 'space' : 'bare');
    box.append(el('div.in'));
    return { update() {} };
  },
};

/** A tile that is one button. */
function big(box, go) {
  const i = icon(), name = el('div.name'), sub = el('div.sub');
  const e = el('button.in.big', { onclick: go }, i, el('div.words', {}, name, sub));
  box.append(e);
  return {
    e, i,
    fit() { e.classList.toggle('wide', box.clientWidth > box.clientHeight * 1.35 && box.clientWidth > 120); },
    set(glyph, a, b) { draw(i, glyph); name.textContent = a; sub.textContent = b; },
  };
}

function place(box, spec, most = cols) {
  box.style.gridColumn = `span ${Math.min(spec.w, most)}`;
  box.style.gridRow = `span ${spec.h}`;
}

/** Where each tile goes: the same rule as the grid in the style sheet, so that
 *  nothing moves when editing ends. With `extra` also every place where one more
 *  tile of that size could be put, and at which position in the list. */
function pack(list, extra, across = cols) {
  const cols = across;
  const rows = [], at = [], spots = [];
  const first = (w, h, take) => {
    const mask = 2 ** w - 1;
    for (let y = 0; ; y++) for (let x = 0; x + w <= cols; x++) {
      let free = true;
      for (let k = 0; k < h && free; k++) free = !((rows[y + k] || 0) & mask << x);
      if (!free) continue;
      if (take) for (let k = 0; k < h; k++) rows[y + k] = (rows[y + k] || 0) | mask << x;
      return { x, y, w, h };
    }
  };
  const look = i => { if (extra) spots.push({ i, ...first(Math.min(extra.w, cols), extra.h, false) }); };
  list.forEach((s, i) => { look(i); at.push(first(Math.min(s.w, cols), s.h, true)); });
  look(list.length);
  return { at, spots };
}
function seat(e, p) {
  e.style.gridColumn = `${p.x + 1} / span ${p.w}`;
  e.style.gridRow = `${p.y + 1} / span ${p.h}`;
}
/** While editing, every tile has its place by number, so one can be lifted out. */
function arrange() {
  const list = here().tiles, { at } = pack(list);
  for (const t of tiles) {
    const p = at[list.indexOf(t.spec)];
    if (!p) continue;
    if (moving && moving.t === t) seat(moving.spot, p); else seat(t.box, p);
  }
}

// Tiles lay themselves out again whenever their size changes, for any reason.
const sizes = new ResizeObserver(list => { for (const { target } of list) { const t = tiles.find(t => t.box === target); if (t) t.fit(); } });

/** A tile that keeps itself up to date. `dress` adds what it needs where it is. */
function makeTile(spec, dress, most) {
  const box = el('div.tile'), t = { spec, box };
  place(box, spec, most);
  let made = null;
  t.update = () => {
    const k = KINDS[spec.kind], it = k.of ? find(spec.of) : k.num ? thing(k.num, spec.num) : {};
    // A channel can go away and come back.
    if (!it !== !made || !box.firstChild || (!it && k.num)) {
      box.replaceChildren();
      made = it ? MAKE[spec.kind](spec, box) : null;
      if (!it) box.append(el('div.gone', {}, k.num ? det.sounds && det.voices ? `This ${k.num} was removed` : '' : spec.of.includes('v') ? 'This mic was removed' : 'This channel was removed'));
      dress(t, made);
      if (box.isConnected) { if (made && made.fit) made.fit(); gather(); }
    }
    if (!made) return;
    if (it.color) box.style.setProperty('--c', it.color);
    made.update(it);
  };
  t.fit = () => made && made.fit && made.fit();
  return t;
}

let shownPage = null;
function build() {
  if (moving) moving.stop(false);
  if (editing) mark();
  sizes.disconnect();
  look();
  parts = [];
  // A channel that was open may have been removed.
  if (/^[cv]\d/.test(at) && !find(at)) at = wide ? 'mixer' : '';
  const inner = /^(sound|voice):(\d+)$/.exec(at);
  if (inner && det.sounds && det.voices && !thing(inner[1], +inner[2])) at = inner[1] + 's';
  if (tab && !basicTabs().some(t => t[0] === tab)) tab = '';
  endCompare(at.startsWith('voice:') ? +at.slice(6) : 0);
  letGo();
  const listed = !simple() && !editing && wide;
  side.hidden = !listed;
  if (listed) {
    // Searching goes on while the page beside it changes.
    const busy = nav && side.contains(document.activeElement), down = side.scrollTop;
    if (!busy || nav.shape !== shape()) { nav = navigation(); nav.shape = shape(); side.replaceChildren(nav.e); side.scrollTop = down; }
  } else nav = null;
  // The list takes room from the page, and so does the bar: when the page opens, it isn't there yet.
  if (main.clientWidth !== room || main.clientHeight !== high) measure();
  document.body.classList.toggle('edit', !!editing);
  if (!editing && (simple() ? tab === 'sounds' || tab === 'voices' : at !== 'mixer' && at !== 'tiles')) { tiles = []; return buildPanel(); }
  waiting = !simple() && at === 'mixer' && !det.app;
  const list = pages();
  if (custom()) page = tab ? +tab.slice(1) : home();
  page = clamp(page, 0, list.length - 1);
  shownPage = list[page];
  fitGrid(shownPage);
  const grid = el('div.grid'), top = main.scrollTop;
  tiles = list[page].tiles.map(spec => makeTile(spec, (t, made) => {
    if (editing) handles(t); else if (made && flat()) spec.kind === 'mix' ? t.box.classList.add('stay') : movable(t);
  }));
  tiles.plain = flat();
  grid.append(...tiles.map(t => t.box));
  main.replaceChildren(grid);
  if (!simple() && !editing && at === 'mixer' && det.app) { const seg = mixerTop(); if (seg) main.prepend(seg); main.append(mixerExtras()); }
  if (!simple() && !editing && at === 'tiles') main.prepend(homeRow());
  if (!tiles.length) main.append(el('div.empty', {}, el('p', {}, editing ? 'Nothing here yet. Press + to add something, or start from a layout.' : 'This page is empty.'), el('button.do.main', { onclick: gallery }, sign('board'), 'Choose a layout')));
  if (editing) arrange();
  refresh();
  tiles.forEach(t => { t.fit(); sizes.observe(t.box); });
  gather();
  main.scrollTop = top;
  lightUp();
}

// ---------------------------------------------------------------- Moving bars

let bars = [];
function gather() {
  bars = [...main.querySelectorAll('.level'), ...minis.flatMap(m => [...m.box.querySelectorAll('.level')])].map(e => ({ e, id: e.dataset.meter }));
}
const shown = {};
let drawn = 0;
function meters(v) {
  for (const k in v) {
    const m = shown[k] || (shown[k] = { l: 0, h: 0, l0: -1, h0: -1 });
    m.l = Math.max(m.l, v[k] / 100);
    m.h = Math.max(m.h, m.l);
  }
}
function frame(now) {
  requestAnimationFrame(frame);
  const dt = Math.min(.1, (now - drawn) / 1000);
  drawn = now;
  if (document.hidden) return;
  // As fast as the app's own bars fall.
  for (const k in shown) { const m = shown[k]; m.l = Math.max(0, m.l - 1.3 * dt); m.h = Math.max(m.l, m.h - .22 * dt); }
  for (const b of bars) {
    const m = shown[b.id];
    if (!m) continue;
    const l = m.l.toFixed(3), h = m.h.toFixed(3);
    if (b.l !== l) b.e.style.setProperty('--l', b.l = l);
    if (b.h !== h) b.e.style.setProperty('--h', b.h = h);
  }
}
requestAnimationFrame(frame);

// ---------------------------------------------------------------- Top bar

function header() {
  if (!state) return;
  document.body.classList.toggle('viewer', viewer);
  look();
  document.body.classList.toggle('basic', flat());
  bar.hidden = false;
  bar.classList.toggle('twofold', !simple() && at === 'tiles' && !editing);
  const other = (mode, label) => el('button.do', { onclick: () => setMode(mode), title: mode === 'basic' ? 'Only what you use every day' : 'All settings, and pages of your own' }, label);
  const shows = simple() ? basicTabs() : [];
  const title = shows.length > 1 ? el('div.tabs', { role: 'tablist' }, shows.map(([k, label]) => el('button.tab' + (k === tab ? '.on' : ''), { role: 'tab', 'aria-selected': k === tab, onclick: () => { tab = k; main.scrollTop = 0; header(); measure(); build(); } }, label))) : el('div.title', {}, 'SiR Audio');
  if (simple()) return bar.replaceChildren(...[title, viewer ? el('span.chip', {}, 'View only') : null, awakeButton(), other('advanced', 'Advanced')].filter(Boolean));
  const tool = (name, label, go) => el('button.tool', { onclick: go, 'aria-label': label, title: label }, sign(name));
  const back = wide || !at || editing ? null : el('button.tool', { onclick: () => go(above()), 'aria-label': 'Back to all sections', title: 'Back' }, sign('left'));
  if (!editing && at !== 'tiles') return bar.replaceChildren(...[back, el('div.title', {}, sectionName()), viewer ? el('span.chip', {}, 'View only') : null, awakeButton(), other('basic', 'Basic')].filter(Boolean));
  const old = bar.querySelector('.tabs'), left = old ? old.scrollLeft : 0;
  const tabs = el('div.tabs', { role: 'tablist' }, pages().map((p, i) =>
    el('button.tab' + (i === page ? '.on' : ''), { role: 'tab', 'aria-selected': i === page, onclick: () => {
      if (i === page) return editing ? pageSheet() : main.scrollTo({ top: 0, behavior: 'smooth' });
      page = i; main.scrollTop = 0; header(); build();
    }, title: !editing && i === home() ? 'Your Basic view' : null }, p.name, editing && i === page ? sign('edit') : !editing && i === home() ? sign('phone') : null)));
  if (editing) bar.replaceChildren(tabs, undoer(), tool('add', 'Add something', addSheet), tool('close', 'Cancel', cancelEdit), el('button.do.main', { onclick: finishEdit }, 'Done'));
  else bar.replaceChildren(...[back, el('div.title.narrow', {}, sectionName()), tabs, viewer ? el('span.chip', {}, 'View only') : null, tool('edit', 'Edit this page', startEdit), tool('add', 'Add a page', gallery), awakeButton(), other('basic', 'Basic')].filter(Boolean));
  tabs.scrollLeft = left;
  const on = tabs.querySelector('.on');
  if (on && (on.offsetLeft < tabs.scrollLeft || on.offsetLeft + on.offsetWidth > tabs.scrollLeft + tabs.clientWidth)) tabs.scrollLeft = on.offsetLeft - 20;
}

let hush = 0;
function note(words, ms = 2600, more) {
  clearTimeout(hush);
  $('#note').replaceChildren(words, ...more ? [el('button.do', { onclick: more.go }, more.label)] : []);
  $('#note').hidden = false;
  if (ms) hush = setTimeout(quiet, ms);
}
function quiet() { $('#note').hidden = true; }

// ---------------------------------------------------------------- Sheets

let sheetGone = null;
function closeSheet() {
  const s = $('.shade');
  if (!s) return;
  s.remove();
  if (editing) mark();
  const f = sheetGone;
  sheetGone = null;
  if (f) f();
}
function sheet(title, ...body) {
  // Drawing one again keeps the place in it.
  const old = $('.shade');
  const at = old && old.dataset.title === title ? old.querySelector('.scroll').scrollTop : 0;
  if (old) old.remove();
  const scroll = el('div.scroll', {}, body);
  const s = el('div.shade', { 'data-title': title, onclick: e => e.target === s && closeSheet() },
    el('div.sheet', { role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
      el('div.head', {}, el('h2', {}, title), el('button.tool', { onclick: closeSheet, 'aria-label': 'Close' }, sign('close'))), scroll));
  document.body.append(s);
  scroll.scrollTop = at;
  return s;
}
addEventListener('keydown', e => {
  if (e.key === 'Escape') { if (moving) moving.stop(false); else closeSheet(); }
  if (editing && !moving && !$('.shade') && (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); undo(); }
});

const line = o => el('button.row' + (o.on ? '.on' : ''), { onclick: () => { if (!o.stay) closeSheet(); o.go(); }, c: o.color },
  icon(o.glyph), el('span.grow', {}, o.label, o.about ? el('small', {}, o.about) : null), o.on ? sign('check') : null);
const choice = (title, list) => sheet(title, el('div.list', {}, list.map(line)));

function presets(of) {
  const t = find(of);
  const go = (kind, mine, v) => () => { for (const k of [...held.keys()]) if (/^(band|gains) /.test(k) || k.includes(' eq.')) held.delete(k); send({ t: 'preset', id: t.base, kind, mine, v }); };
  const own = state.mine[t.mic ? 'mic' : 'sound'];
  const out = [];
  if (own.length) out.push(el('h3', {}, 'Your own'), el('div.list', {}, own.map(p => el('div.pair2', {}, line({ label: p.name, glyph: hello.glyphs.preset, on: p.name === t.preset, go: go(p.kind, true, p.name) }),
    el('button.tool', { 'aria-label': `Delete ${p.name}`, onclick: () => ask(`Delete the preset ${p.name}?`, 'Channels that use it keep their sound.', 'Delete it', () => send({ t: 'forget', mic: t.mic, v: p.name })) }, sign('remove'))))));
  for (const k of hello.presets) {
    if ((k.kind === 'Mic') !== t.mic) continue;
    out.push(el('h3', {}, k.label), el('div.list', {}, k.names.map(n => line({ label: n, glyph: hello.glyphs.eq, on: n === t.preset && !own.some(p => p.name === n), go: go(k.kind, false, n) }))));
  }
  const name = el('input', { type: 'text', maxlength: 40, placeholder: 'Name', 'aria-label': 'Name of the preset' });
  const keep = () => { const v = name.value.trim(); if (!v) return note('Give it a name first'); send({ t: 'save', id: t.base, v }); closeSheet(); note(`Saved ${v}`); };
  sheet(`Preset for ${t.name}`, out, el('h3', {}, 'Save as a preset'), el('div.pair2', {}, name, el('button.do.main', { onclick: keep }, sign('save'), 'Save')));
}

function chips(list, now, set, swatch) {
  return el('div.chips', {}, list.map(([v, label, color]) => {
    const on = JSON.stringify(v) === JSON.stringify(now);
    const b = el('button' + (swatch && color ? '.swatch' : ''), { 'aria-pressed': String(on), onclick: () => set(v), 'aria-label': label }, swatch && color ? '' : label);
    if (color) b.style.setProperty('--s', color);
    b.classList.toggle('on', on);
    return b;
  }));
}

/** What only this device looks like, for the Appearance section. */
function deviceLook() {
  const l = layout.look;
  const set = k => v => { l[k] = v; save(); skin(); header(); refresh(); };
  const like = list => [['app', 'Like the app'], ...list.map(i => [i.id, i.label])];
  const colours = [...new Set(hello.themes.map(t => t.styles.Studio.accent)), '#e5484d', '#f2784b', '#e8b339', '#46c07a', '#4a9df0', '#8b7cf6', '#e26fb4'].slice(0, 14);
  const parse = c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16));
  return [
    el('h3', {}, 'Theme'), chips(like(hello.themes), l.theme, set('theme')),
    el('h3', {}, 'Accent colour'), chips([['app', 'Like the app'], [null, "The theme's own"], ...colours.map(c => [parse(c), 'Accent ' + c, c])], l.accent, set('accent'), true),
    el('h3', {}, 'Style'), chips(like(hello.styles), l.style, set('style')),
    el('h3', {}, 'Icons'), chips(like(hello.sets), l.icons, set('icons')),
    el('h3', {}, 'Level bars'), chips(like(hello.bars), l.bars, set('bars')),
    el('h3', {}, 'Size'), chips([['small', 'Small'], ['normal', 'Normal'], ['large', 'Large']], l.size, set('size')),
    el('h3', {}, 'Basic shows'), homeChoice(),
    el('h3', {}, 'Also in Basic'), basicChoice(),
    el('h3', {}, 'Keep the screen on'), chips([[true, 'Yes'], [false, 'No']], l.awake, setAwake),
    el('div.hint', {}, "Not every browser allows this. If the screen still turns off, change it in the device's own settings."),
    el('h3', {}, 'Pages and look'),
    el('div.actions', {},
      el('button.do', { onclick: exportSheet }, sign('copy'), 'Export'),
      el('button.do', { onclick: importSheet }, sign('paste'), 'Import'),
      el('button.do.bad', { onclick: () => choice('Start over?', [
        { label: 'Reset pages and look', about: 'Only on this device. This can’t be undone.', glyph: hello.glyphs.undo, go: () => { layout = clean(null); page = 0; save(); skin(); header(); build(); note('Back to the usual pages'); } },
        { label: 'Keep mine', glyph: hello.glyphs.close, go() {} },
      ]) }, sign('undo'), 'Reset')),
    el('div.hint', {}, `This device is “${hello.name}”. Its pages and look are saved on the PC. SiR Audio ${hello.version}`)];
}

function exportSheet() {
  const all = pages(), first = home();
  const words = JSON.stringify({ app: 'SiR Audio dashboard', ...layout, basic: { ...layout.basic, page: first < 0 ? null : { i: first, name: all[first].name } }, pages: all });
  const area = el('textarea', { readonly: true, 'aria-label': 'Your pages as text' });
  area.value = words;
  sheet('Export', el('div.hint', {}, 'Your pages and look, to use on another device. It holds no codes or passwords.'), area, el('div.actions', {},
    el('button.do', { onclick: () => { area.focus(); area.select(); area.setSelectionRange(0, words.length); note(document.execCommand('copy') ? 'Copied' : 'Hold the text to copy it'); } }, sign('copy'), 'Copy'),
    el('button.do', { onclick: () => {
      const url = URL.createObjectURL(new Blob([words], { type: 'application/json' }));
      el('a', { href: url, download: 'sir-audio-dashboard.json' }).click();
      setTimeout(() => URL.revokeObjectURL(url), 5000);
    } }, sign('save'), 'Save as a file')));
}

function importSheet() {
  const area = el('textarea', { placeholder: 'Paste it here', 'aria-label': 'Pages as text', autocapitalize: 'off', spellcheck: 'false' });
  const file = el('input', { type: 'file', accept: '.json,application/json', hidden: true, onchange: async () => { if (file.files[0] && file.files[0].size < 200000) area.value = await file.files[0].text(); } });
  const use = () => {
    let v;
    try { v = JSON.parse(area.value); } catch { v = null; }
    if (!v || !Array.isArray(v.pages) || !v.pages.length) return note("That isn't an exported dashboard");
    const c = clean(v);
    if (new Blob([JSON.stringify(c)]).size > 60000) return note('That is too large');
    layout = { ...c, mode: 'advanced' };
    at = 'tiles';
    page = 0;
    closeSheet(); save(); skin(); header(); build();
    note('Imported');
  };
  sheet('Import', el('div.hint', {}, 'This replaces the pages and look on this device.'), area, file, el('div.actions', {},
    el('button.do', { onclick: () => file.click() }, 'Choose a file'), el('button.do.main', { onclick: use }, 'Use it')));
}

// ---------------------------------------------------------------- Editing

const copy = v => JSON.parse(JSON.stringify(v));
/** While editing, the page for Basic carries a mark, so it can move and be removed. */
function startEdit() {
  const src = (layout.pages || usual()).map(page => { const { tiles, c, r } = live(page); return { page, tiles: JSON.stringify(tiles), c, r }; }), i = home();
  // What is edited is what is seen. `key` leads back to how the page was saved.
  const p = src.map((s, key) => ({ name: s.page.name, tiles: JSON.parse(s.tiles), fill: s.page.fill, c: s.c, r: s.r, key, home: key === i || undefined }));
  editing = { pages: p, src, past: [], now: JSON.stringify(p), start: JSON.stringify(p) };
  header();
  measure();
  build();
}
/** Remembers how it was before the last change, if there was one. */
function mark() {
  const now = JSON.stringify(editing.pages);
  if (now !== editing.now) {
    editing.past.push(editing.now);
    if (editing.past.length > 60) editing.past.shift();
    editing.now = now;
  }
  const b = $('#undo');
  if (b) b.disabled = !editing.past.length;
}
function undo() {
  mark();
  if (!editing.past.length) return;
  editing.now = editing.past.pop();
  editing.pages = JSON.parse(editing.now);
  page = clamp(page, 0, editing.pages.length - 1);
  header();
  build();
}
const undoer = () => el('button.tool', { id: 'undo', onclick: undo, disabled: !editing.past.length, 'aria-label': 'Undo', title: 'Undo' }, sign('undo'));
function cancelEdit() {
  const leave = () => { editing = null; header(); measure(); build(); };
  if (JSON.stringify(editing.pages) === editing.start) return leave();
  choice('Throw your changes away?', [
    { label: 'Throw them away', glyph: hello.glyphs.remove, go: leave },
    { label: 'Keep editing', glyph: hello.glyphs.edit, go() {} },
  ]);
}
function finishEdit() {
  // Untouched pages keep following the channels.
  if (JSON.stringify(editing.pages) !== editing.start) {
    const all = editing.pages.map(({ name, tiles, fill, c, r, key }) => {
      const s = editing.src[key];
      return s && s.tiles === JSON.stringify(tiles) ? { ...s.page, name } : { name, tiles, fill, c: fill && c || across, r };
    });
    if (new Blob([JSON.stringify(all)]).size > 60000) return note('That is too much for one device');
    const had = home() >= 0, i = editing.pages.findIndex(p => p.home);
    layout.pages = all;
    setHome(i);
    note(had && i < 0 ? 'Saved. Basic shows the standard view again' : i >= 0 && !layout.pages[i].tiles.length ? 'Saved. Your Basic page is empty, so Basic shows the standard view' : 'Saved', had && i < 0 ? 5000 : 2600);
  }
  editing = null;
  header();
  measure();
  build();
}

const here = () => editing ? editing.pages[page] : shownPage;

/** Above a page of one's own: whether Basic shows it. */
function homeRow() {
  const yes = home() === page, empty = !shownPage.tiles.length;
  const use = i => () => { setHome(i); header(); build(); note(i < 0 ? 'Basic shows the standard view again' : `Basic now shows ${shownPage.name}`); };
  return el('div.homerow' + (yes ? '.on' : ''), {}, sign('phone'), el('span.grow', {}, yes ? empty ? 'This is your Basic view, but it is empty. Until something is on it, Basic shows the standard view.' : 'This is your Basic view.' : empty ? 'Put something on this page first to use it as your Basic view.' : 'Basic can show this page instead of the standard view.'),
    yes ? el('button.do', { onclick: use(-1) }, 'Use the standard view') : el('button.do.main', { onclick: use(page), disabled: empty }, 'Use as my Basic view'));
}
/** The same choice, for the Appearance section. */
function homeChoice() {
  const all = layout.pages || usual(), i = home();
  const out = [chips([[-1, 'Standard view'], ...all.map((p, n) => [n, p.name])], i, n => { setHome(n); refresh(); })];
  if (i >= 0 && !all[i].tiles.length) out.push(el('div.hint', {}, 'That page is empty, so Basic shows the standard view for now.'));
  if (i >= 0 && all.length > 1) out.push(el('h3', {}, 'Tabs for my other pages in Basic'), chips([[true, 'Yes'], [false, 'No']], layout.basic.tabs, v => { layout.basic = { ...layout.basic, tabs: v }; save(); refresh(); }));
  out.push(el('div.hint', {}, 'The standard view has volumes, mutes, ChatMix and the mic. Make pages of your own under My pages.'));
  return out;
}

/** Which targets a kind of tile can have. */
function targets(kind) {
  const what = KINDS[kind].of, sound = [...state.channels.map(c => c.id), 'mic', ...state.mics.map(m => m.id)];
  if (what === 'sound') return sound;
  const all = ['master', ...sound];
  return what === 'meter' ? [...all, 's:master'] : [...all, ...all.map(t => 's:' + t)];
}
const pickTarget = (kind, now, go) => targets(kind).map(find).filter(Boolean).map(t => ({ label: t.name, glyph: t.icon, color: t.color, on: t.id === now, go: () => go(t.id) }));
const pickEffect = (of, now, go) => Object.keys(find(of).fx).map(k => ({ label: EFFECTS[k][0], glyph: hello.glyphs[EFFECTS[k][1]], on: k === now, go: () => go(k) }));

function addSheet() {
  const add = (kind, more) => {
    if (here().tiles.length >= MOST.tiles) return note('This page is full');
    const k = KINDS[kind];
    here().tiles.push({ kind, w: k.w, h: k.h, ...more });
    build();
    main.scrollTo({ top: main.scrollHeight, behavior: 'smooth' });
    if (kind === 'label') tileSheet(tiles[tiles.length - 1]);
  };
  choice('Add', Object.entries(KINDS).map(([kind, k]) => ({
    label: k.name, about: k.about, glyph: hello.glyphs[k.glyph], go: () => {
      if (kind === 'label') return add(kind, { text: 'Heading' });
      if (k.num) return pickThing(k.num, null, num => add(kind, { num }));
      if (!k.of) return add(kind, {});
      choice(k.name, pickTarget(kind, null, of => {
        if (kind !== 'fx') return add(kind, { of });
        choice('Effect', pickEffect(of, null, fx => add(kind, { of, fx })));
      }));
    },
  })));
}

function stepper(label, get, set) {
  const b = el('b', {}, String(get()));
  const by = (d, name) => el('button.key', { onclick: () => { set(get() + d); b.textContent = get(); }, 'aria-label': `${label} ${d > 0 ? 'more' : 'less'}` }, icon(hello.glyphs[name]));
  return el('div.step', {}, el('span', {}, label), by(-1, 'left'), b, by(1, 'right'));
}

function tileSheet(t) {
  const s = t.spec, k = KINDS[s.kind], list = here().tiles, at = list.indexOf(s);
  const again = () => { build(); tileSheet(tiles[list.indexOf(s)]); };
  const size = (key, most) => stepper(key === 'w' ? 'Width' : 'Height', () => s[key], v => { const n = least(s.kind, key === 'w' ? v : s.w, key === 'h' ? v : s.h); s.w = Math.min(n.w, BROAD); s.h = Math.min(n.h, HIGH); if (key === 'w') s.w = Math.min(s.w, most); slideTo(arrange); });
  const body = [];
  if (s.kind === 'label') body.push(el('input', { type: 'text', maxlength: 40, value: s.text, 'aria-label': 'Text', oninput: e => { s.text = e.target.value || ' '; t.box.querySelector('.name').textContent = s.text; } }));
  if (k.of) {
    const it = find(s.of);
    body.push(el('div.list', {}, line({ label: it ? it.name : 'Removed channel', about: 'What it controls', glyph: it ? it.icon : hello.glyphs.warn, color: it && it.color, go: () => choice('What it controls', pickTarget(s.kind, s.of, of => { s.of = of; if (s.kind === 'fx' && !(s.fx in find(of).fx)) s.fx = 'gate'; again(); })) })));
    if (s.kind === 'fx' && it) body.push(el('div.list', {}, line({ label: EFFECTS[s.fx][0], about: 'Effect', glyph: hello.glyphs[EFFECTS[s.fx][1]], go: () => choice('Effect', pickEffect(s.of, s.fx, fx => { s.fx = fx; again(); })) })));
  }
  if (k.num) {
    const it = thing(k.num, s.num);
    body.push(el('div.list', {}, line({ label: it ? it.name : `Removed ${k.num}`, about: k.name, glyph: it ? it.icon : hello.glyphs.warn, color: it && it.color, go: () => pickThing(k.num, s.num, num => { s.num = num; again(); }) })));
    if (s.kind === 'voice') body.push(chips([[false, 'On and off'], [true, 'Only while held']], !!s.held, v => { s.held = v; again(); }));
  }
  body.push(size('w', cols), size('h', HIGH));
  const shift = d => { const n = clamp(list.indexOf(s) + d, 0, list.length - 1); list.splice(list.indexOf(s), 1); list.splice(n, 0, s); again(); };
  const doing = [
    el('button.do', { onclick: () => shift(-1), disabled: at === 0 }, sign('left'), 'Earlier'),
    el('button.do', { onclick: () => shift(1), disabled: at === list.length - 1 }, 'Later', sign('right')),
    el('button.do', { onclick: () => { closeSheet(); if (list.length < MOST.tiles) { list.splice(at + 1, 0, { ...s }); build(); } } }, sign('copy'), 'Copy'),
  ];
  if (editing.pages.length > 1) doing.push(el('button.do', { onclick: () => choice('Move to page', editing.pages.map((p, i) => ({ label: p.name, glyph: hello.glyphs.mixer, on: i === page, go: () => { if (i === page) return; list.splice(list.indexOf(s), 1); p.tiles.push(s); build(); note(`Moved to ${p.name}`); } }))) }, sign('move'), 'Other page'));
  doing.push(el('button.do.bad', { onclick: () => { closeSheet(); list.splice(at, 1); build(); } }, sign('remove'), 'Remove'));
  sheet(k.name, body, el('div.actions', {}, doing));
}

function pageSheet() {
  const p = here(), all = editing.pages;
  const redo = () => { header(); build(); };
  const shift = d => { all.splice(page, 1); page = clamp(page + d, 0, all.length); all.splice(page, 0, p); redo(); pageSheet(); };
  sheet('Page',
    el('input', { type: 'text', maxlength: 24, value: p.name, 'aria-label': 'Name of the page', oninput: e => { p.name = e.target.value.trim() || 'Page'; header(); } }),
    el('div.actions', {},
      el('button.do', { onclick: () => shift(-1), disabled: page === 0 }, sign('left'), 'Earlier'),
      el('button.do', { onclick: () => shift(1), disabled: page === all.length - 1 }, 'Later', sign('right')),
      el('button.do', { disabled: all.length >= MOST.pages, onclick: gallery }, sign('add'), 'New page'),
      viewer ? null : el('button.do', { onclick: keepSheet }, sign('save'), 'Save as a layout'),
      el('button.do.bad', { disabled: all.length < 2, onclick: () => { closeSheet(); all.splice(page, 1); redo(); } }, sign('remove'), 'Remove')));
}

/** What is on top of a tile while editing. Tap for options. A mouse can drag it
 *  from anywhere, a finger by its grip or after holding it for a moment: a quick
 *  swipe still scrolls the page. */
function handles(t) {
  const over = el('button.over', { onclick: () => { if (Date.now() - dropped > 350) tileSheet(t); }, oncontextmenu: e => e.preventDefault(), 'aria-label': `Options for ${KINDS[t.spec.kind].name}` });
  const grab = el('div.grab', { 'aria-hidden': 'true' }, sign('move')), size = el('div.size', { 'aria-hidden': 'true' }, sign('size'));
  t.box.append(over, grab, size);
  const start = (e, resize) => { if (e.button || moving) return; e.preventDefault(); lift(t, e, resize); };
  grab.addEventListener('pointerdown', e => start(e, false));
  size.addEventListener('pointerdown', e => start(e, true));
  over.addEventListener('pointerdown', e => holdToMove(t, e));
  // Once a tile is held, the finger moves it and no longer the page.
  over.addEventListener('touchmove', e => { if (moving) e.preventDefault(); }, { passive: false });
}
/** In the mixer a strip is moved by its picture, name or number. */
function movable(t) {
  const inside = t.box.firstChild, on = e => e.target.closest('.badge, .name, .num');
  inside.classList.add('movable');
  inside.querySelector('.badge').title = inside.querySelector('.name').title = viewer ? '' : 'Hold and drag to move';
  inside.addEventListener('pointerdown', e => { if (!viewer && on(e)) holdToMove(t, e); });
  inside.addEventListener('touchmove', e => { if (moving) e.preventDefault(); }, { passive: false });
  inside.addEventListener('contextmenu', e => { if (on(e)) e.preventDefault(); });
}
function holdToMove(t, from) {
  if (from.button || moving) return;
  let timer = 0;
  const off = () => { clearTimeout(timer); for (const k of ['pointermove', 'pointerup', 'pointercancel']) removeEventListener(k, watch); };
  const watch = e => {
    if (e.pointerId !== from.pointerId) return;
    const far = Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY);
    if (e.type !== 'pointermove') off();
    else if (from.pointerType === 'mouse') { if (far > 5) { off(); lift(t, from, false); moving.move(e); } }
    else if (far > 9) off();
  };
  for (const k of ['pointermove', 'pointerup', 'pointercancel']) addEventListener(k, watch);
  if (from.pointerType !== 'mouse') timer = setTimeout(() => { off(); if (t.box.isConnected && !moving) lift(t, from, false); }, 280);
}

let moving = null, dropped = 0;
const calm = matchMedia('(prefers-reduced-motion: reduce)');

/** Makes a change to the grid and lets everything slide to its new place. */
function slideTo(change) {
  const all = tiles.filter(t => !moving || moving.t !== t).map(t => t.box);
  if (moving) all.push(moving.spot);
  const was = all.map(b => b.getBoundingClientRect());
  all.forEach(b => { if (b.slide) b.slide.cancel(); b.slide = null; });
  change();
  if (calm.matches) return;
  all.map(b => b.getBoundingClientRect()).forEach((now, i) => glide(all[i], was[i].left - now.left, was[i].top - now.top));
}
function glide(b, x, y) {
  if (calm.matches || (Math.abs(x) < 1 && Math.abs(y) < 1)) return;
  const a = b.slide = b.animate([{ transform: `translate(${x}px, ${y}px)` }, { transform: 'none' }], { duration: 190, easing: 'cubic-bezier(.2, .8, .3, 1)' });
  a.onfinish = () => { if (b.slide === a) b.slide = null; };
}

/** Takes a tile out of the grid, under the pointer, until it is let go. The spot
 *  it leaves in the grid shows where it will be. */
function lift(t, e, resize) {
  const { box, spec } = t, grid = box.parentNode, list = here().tiles;
  const before = { list: [...list], w: spec.w, h: spec.h }, from = list.indexOf(spec);
  if (box.slide) { box.slide.cancel(); box.slide = null; }
  const r = box.getBoundingClientRect(), x0 = e.clientX, y0 = e.clientY, id = e.pointerId;
  const spot = el('div.spot', { 'aria-hidden': 'true' });
  const top0 = main.scrollTop;
  let x = x0, y = y0, extra = 0, frame = 0, tab = null, now = null;
  // The other tiles don't depend on where this one is, so this is done once.
  const others = list.filter(s => s !== spec), mixer = !editing;
  // In the mixer, ChatMix stays below the strips.
  const spots = pack(others, spec).spots.filter(p => !mixer || p.i < others.length || others.every(s => s.kind !== 'mix'));
  const same = (a, b) => a && b && a.x === b.x && a.y === b.y;
  const tabs = mixer ? [] : [...bar.querySelectorAll('.tab')];
  const full = i => editing.pages[i].tiles.length >= MOST.tiles;

  const m = moving = { t, spot, move, stop };
  Object.assign(box.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
  box.classList.add('lifted');
  grid.append(spot);
  document.body.classList.add('moving', resize ? 'resizing' : 'placing');
  if (!resize) tabs.forEach((b, i) => { if (i !== page) b.classList.add(full(i) ? 'cant' : 'can'); });
  arrange();
  now = pack(list).at[from];
  // After the last tile there may be room too.
  const end = spots[spots.length - 1];
  const last = resize || same(end, now) || pack(list).at.some(p => p.x < end.x + end.w && end.x < p.x + p.w && p.y < end.y + end.h && end.y < p.y + p.h) ? null : el('div.free', { 'aria-hidden': 'true' });
  if (last) { seat(last, end); grid.append(last); }
  if (navigator.vibrate && e.pointerType === 'touch') navigator.vibrate(12);

  function move(e) {
    if (e.pointerId !== id) return;
    x = e.clientX;
    y = e.clientY;
    follow();
  }
  function follow() {
    const g = grid.getBoundingClientRect(), a = (g.width + 8) / cols, b = row + 8;
    if (resize) {
      // The edges stay with the finger, and the spot shows the whole cells.
      const down = main.scrollTop - top0;
      const w = clamp(r.width + x - x0 + extra, a * .8, g.width), h = clamp(r.height + y - y0 + down, b * .7, b * HIGH - 8);
      Object.assign(box.style, { top: r.top - down + 'px', width: w + 'px', height: h + 'px' });
      const want = least(spec.kind, clamp(Math.round((w + 8) / a), 1, cols), clamp(Math.round((h + 8) / b), 1, HIGH));
      if (want.w !== Math.min(spec.w, cols) || want.h !== spec.h) slideTo(() => { Object.assign(spec, want); arrange(); });
      return;
    }
    const X = r.left + x - x0, Y = r.top + y - y0;
    box.style.transform = `translate(${x - x0}px, ${y - y0}px)`;
    const under = document.elementFromPoint(x, y), over = under && under.closest('.tab');
    if (over !== tab) {
      if (tab) tab.classList.remove('aim');
      tab = over && over.classList.contains('can') ? over : null;
      if (tab) tab.classList.add('aim');
      document.body.classList.toggle('away', !!tab);
    }
    if (over) return;
    // The nearest of all places. It only changes when another is clearly nearer.
    const far = p => Math.hypot(p.x * a - (X - g.left), p.y * b - (Y - g.top));
    let best = now, d = far(now) - 12;
    for (const p of spots) {
      const f = far(p);
      if (f < d - .5 || (same(p, best) && best !== now && Math.abs(p.i - from) < Math.abs(best.i - from))) { best = p; d = f; }
    }
    if (same(best, now)) return;
    now = best;
    slideTo(() => { list.splice(list.indexOf(spec), 1); list.splice(now.i, 0, spec); arrange(); });
  }
  /** Near an edge the page, or the row of pages, scrolls along: faster further out. */
  function scroll() {
    frame = requestAnimationFrame(scroll);
    const e = main.getBoundingClientRect(), was = main.scrollTop, left = tabs.length && tabs[0].parentNode;
    if (y < e.top - 4 && left) { const t = left.getBoundingClientRect(); if (!resize) left.scrollLeft += x > t.right - 36 ? 6 : x < t.left + 36 ? -6 : 0; return; }
    const up = e.top + 48 - y, down = y - (e.bottom - 56);
    if (up > 0 && y < y0 + 4 || down > 0 && y > y0 - 4) main.scrollTop += up > 0 ? -Math.min(14, 1 + up / 4) : Math.min(14, 1 + down / 4);
    // A tile at the right edge has no room to be pulled wider, so it goes on growing.
    const push = resize && x > innerWidth - 16;
    if (push) extra = Math.min(extra + 4, grid.clientWidth);
    if (push || main.scrollTop !== was) follow();
  }
  function stop(keep) {
    cancelAnimationFrame(frame);
    for (const k of ['pointermove', 'pointerup', 'pointercancel']) removeEventListener(k, on);
    removeEventListener('blur', lost);
    tabs.forEach(b => b.classList.remove('can', 'cant', 'aim'));
    document.body.classList.remove('moving', 'resizing', 'placing', 'away');
    const to = keep && tab ? tabs.indexOf(tab) : -1, was = box.getBoundingClientRect();
    dropped = Date.now();
    slideTo(() => {
      if (!keep) { list.splice(0, list.length, ...before.list); spec.w = before.w; spec.h = before.h; }
      moving = null;
      spot.remove();
      if (last) last.remove();
      box.classList.remove('lifted');
      for (const k of ['left', 'top', 'width', 'height', 'transform']) box.style[k] = '';
      if (to < 0) arrange();
    });
    if (to >= 0) {
      list.splice(list.indexOf(spec), 1);
      editing.pages[to].tiles.push(spec);
      build();
      return note(`Moved to ${editing.pages[to].name}`);
    }
    if (box.slide) box.slide.cancel();
    glide(box, was.left - box.getBoundingClientRect().left, was.top - box.getBoundingClientRect().top);
    if (editing) return mark();
    if (keep) reorder(before.list, list);
  }
  const on = e => { if (e.pointerId === id) e.type === 'pointermove' ? move(e) : stop(e.type === 'pointerup'); };
  const lost = () => stop(false);
  for (const k of ['pointermove', 'pointerup', 'pointercancel']) addEventListener(k, on);
  addEventListener('blur', lost);
  frame = requestAnimationFrame(scroll);
  follow();
  return m;
}

/** Tells the PC where a strip went. Some mics may not be shown here, so its place
 *  is found by the strip after it. */
function reorder(was, now) {
  const ids = l => l.filter(s => s.of).map(s => s.of.replace('s:', '')), a = ids(was), b = ids(now);
  if (a.join() === b.join()) return;
  const id = b.find(id => { const rest = l => l.filter(x => x !== id).join(); return rest(a) === rest(b); });
  const next = b[b.indexOf(id) + 1], rest = state.order.filter(x => x !== id);
  const to = next ? rest.indexOf(next) : rest.indexOf(b[b.indexOf(id) - 1]) + 1;
  rest.splice(to, 0, id);
  // Shown at once. If the PC sees it differently, its news puts that right.
  state.order = rest;
  send({ t: 'move', id, to });
}

function drag(handle, { start, move, end }) {
  let g = null;
  handle.addEventListener('pointerdown', e => {
    if (g || e.button) return;
    e.preventDefault();
    try { handle.setPointerCapture(e.pointerId); } catch { /* fine */ }
    g = { id: e.pointerId, x: e.clientX, y: e.clientY, own: start(e) };
  });
  handle.addEventListener('pointermove', e => { if (g && e.pointerId === g.id) move(g.own, e.clientX - g.x, e.clientY - g.y, e); });
  const stop = e => { if (g && e.pointerId === g.id) { const own = g.own; g = null; if (end) end(own); } };
  handle.addEventListener('pointerup', stop);
  handle.addEventListener('pointercancel', stop);
}

// ---------------------------------------------------------------- Keeping the screen on

let lock = null, film = null;
async function stayAwake() {
  const want = layout && layout.look.awake && !document.hidden;
  if (!want) {
    if (lock) { lock.release().catch(() => {}); lock = null; }
    if (film) film.pause();
    return;
  }
  if (navigator.wakeLock) {
    if (lock && !lock.released) return;
    try { lock = await navigator.wakeLock.request('screen'); return; } catch { /* the other way */ }
  }
  // Browsers only have the real thing for encrypted pages. A tiny silent film
  // keeps the screen on in some of them.
  if (!film && HTMLCanvasElement.prototype.captureStream) {
    const c = el('canvas', { width: 2, height: 2 }), g = c.getContext('2d');
    film = el('video', { id: 'wake', playsinline: true, muted: true, loop: true, 'aria-hidden': 'true' });
    film.muted = true;
    film.srcObject = c.captureStream(1);
    setInterval(() => { if (!film.paused) { g.fillStyle = Date.now() % 2 ? '#000' : '#010101'; g.fillRect(0, 0, 2, 2); } }, 1000);
    document.body.append(film);
  }
  if (film) film.play().catch(() => {});
}
// Only allowed after a touch.
addEventListener('pointerup', stayAwake);
/** The same choice in the bar and under Appearance. */
function setAwake(on) {
  layout.look.awake = on;
  save();
  header();
  stayAwake();
  refresh();
  note(on ? 'The screen stays on' : 'The screen turns off as usual');
}
function awakeButton() {
  const on = layout.look.awake, label = 'Keep the screen on: ' + (on ? 'yes' : 'no');
  return el('button.tool.awake' + (on ? '.on' : ''), { 'aria-pressed': String(on), 'aria-label': 'Keep the screen on', title: label, onclick: () => setAwake(!on) }, sign(on ? 'awake' : 'asleep'));
}
// A second finger moves a second fader, instead of zooming the page.
addEventListener('gesturestart', e => e.preventDefault());

