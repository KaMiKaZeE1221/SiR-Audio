'use strict';
// The sections of Advanced mode: the app's own settings, drawn from the table
// that comes with `hello`. Tiles and everything shared live in app.js.

const usualCards = { strip: () => hello.strip, voice: () => hello.voice, app: () => hello.app };
const cardOf = (kind, id) => usualCards[kind]().find(c => c.id === id);
const bases = () => state.channels.map(c => c.id);
const isSound = id => id === 'mic' || /^c\d+$/.test(id);

/** False on a device that may only look. Says so. */
function can() {
  if (viewer) note('This device can only look');
  return !viewer;
}
/** Names, icons and colours, for lists that show them. */
const faces = () => [...state.channels, state.mic].map(c => [c.id, c.name, c.icon, c.color]);
const act = go => (...a) => { if (can()) go(...a); };
const ask = (title, about, yes, go) => choice(title, [
  { label: yes, about, glyph: hello.glyphs.check, go },
  { label: 'Leave it as it is', glyph: hello.glyphs.close, go() {} },
]);

// ---------------------------------------------------------------- Sections

function sections() {
  const g = hello.glyphs;
  return [
    { id: 'mixer', name: 'Mixer', glyph: g.mixer },
    { id: 'mix', name: 'ChatMix', glyph: g.mix },
    { id: 'apps', name: 'Apps', glyph: g.app },
    { id: 'tiles', name: 'My pages', glyph: g.edit, about: 'Tiles of your own' },
    { head: 'Channels' },
    ...state.channels.map(c => ({ id: c.id, name: c.name, glyph: c.icon, color: rgb(c.color), sound: true })),
    { head: 'Microphone' },
    { id: 'mic', name: 'Microphone', glyph: find('mic').icon, color: find('mic').color, sound: true },
    { head: 'Settings' },
    { id: 'devices', name: 'Devices', glyph: g.output },
    { id: 'look', name: 'Appearance', glyph: g.looks },
    { id: 'popup', name: 'Pop-up', glyph: g.screen },
    { id: 'general', name: 'General', glyph: g.gear },
  ];
}
const sectionName = () => (sections().find(s => s.id === at) || { name: 'SiR Audio' }).name;

let seeking = '', newcomers = null, waiting = false, spotlight = '';

/** Opens a section, and scrolls to one of its cards. */
function go(id, card = '') {
  // The pop-up belongs to Appearance, but can be found on its own.
  if (id === 'popup') { id = 'look'; card = 'popup'; }
  if (!wide && !id && history.state && history.state.inside) return history.back();
  if (!wide && id && !at) history.pushState({ inside: true }, '');
  spotlight = card;
  turn(id);
}
function turn(id) {
  at = id;
  main.scrollTop = 0;
  header();
  measure();
  build();
  main.scrollTop = 0;
  lightUp();
}
addEventListener('popstate', () => { if (state && hello && !simple() && !wide && at) { closeSheet(); if (editing) { editing = null; } spotlight = ''; turn(''); } });

function lightUp() {
  const box = spotlight && !waiting && main.querySelector(`[data-card="${spotlight}"]`);
  if (!box) return;
  spotlight = '';
  box.scrollIntoView({ block: 'start' });
  box.classList.add('lit');
  setTimeout(() => box.classList.remove('lit'), 1500);
}

/** The list of sections: beside the page, or a page of its own on a phone. */
function navigation() {
  const list = el('div.navlist'), box = el('input', { type: 'search', placeholder: 'Search settings', 'aria-label': 'Search settings', value: seeking, enterkeyhint: 'search', oninput: () => { seeking = box.value; draw(); } });
  const updates = [];
  const entry = s => {
    const name = el('span.grow', {}, s.name, s.about ? el('small', {}, s.about) : null), off = icon('');
    const b = el('button.row', { onclick: () => { if (s.card !== undefined) { seeking = ''; box.value = ''; } go(s.id, s.card); }, c: s.color }, icon(s.glyph), name, off, wide ? null : sign('right'));
    if (s.card === undefined) updates.push(() => { b.classList.toggle('here', s.id === at); b.setAttribute('aria-current', s.id === at ? 'page' : 'false'); });
    if (s.sound) updates.push(() => {
      const t = find(s.id);
      if (!t) return;
      const mutedNow = muted(s.id);
      off.hidden = !mutedNow;
      if (mutedNow) { draw1(off, hello.glyphs[t.mic ? 'micoff' : 'muted']); off.classList.add('mutedsign'); }
      name.firstChild.data = s.id === 'mic' ? 'Microphone' : t.name;
      draw1(b.firstChild, t.icon);
      b.style.setProperty('--c', t.color);
    });
    return b;
  };
  const draw = () => {
    updates.length = 0;
    const words = seeking.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length) {
      const found = everything().filter(e => words.every(w => e.words.includes(w))).slice(0, 40);
      list.replaceChildren(...(found.length ? found.map(entry) : [el('div.hint.none', {}, 'Nothing found. Pairing, shortcuts, the firewall and updates are only on the PC.')]));
    } else list.replaceChildren(...sections().map(s => s.head ? el('h3', {}, s.head) : entry(s)), el('button.do.newchannel', { onclick: act(addChannel) }, sign('add'), 'Add a channel'));
    updates.forEach(u => u());
  };
  draw();
  return { e: el('div.nav', {}, el('div.seek', {}, box), list), update: () => updates.forEach(u => u()) };
}
const draw1 = (i, glyph) => draw(i, glyph);

/** What can be searched: sections, their cards and every setting in them. */
function everything() {
  const out = [];
  const add = (s, title, card, more = '') => out.push({ id: s.id, card, name: title, about: s.name === title ? '' : s.name, glyph: s.glyph, color: s.color, words: `${title} ${s.name} ${more}`.toLowerCase() });
  const homes = { stream: 'mixer', defaults: 'devices', start: 'general', updates: 'general', log: 'general' };
  const all = sections().filter(s => s.id), by = id => all.find(s => s.id === id);
  for (const s of all) {
    add(s, s.name, '');
    if (!s.sound) continue;
    add(s, s.id === 'mic' ? 'Icon and colour' : 'Name, icon and colour', 'face', 'rename duplicate remove move');
    for (const c of s.id === 'mic' ? hello.voice : hello.strip) add(s, c.title, c.id, c.items.map(i => i.label + (i.list || []).map(o => ' ' + o.label)).join(' ') + (c.id === 'eq' ? ' preset band' : ''));
    if (s.id !== 'mic') add(s, 'Apps in this channel', 'apps');
    add(s, 'Own sound device', 'device');
  }
  for (const c of hello.app) add(by(homes[c.id] || 'look'), c.title, c.id, c.items.map(i => i.label + (i.list || []).map(o => ' ' + o.label)).join(' '));
  for (const [id, card, title, more] of [
    ['apps', 'rest', 'New apps go to', 'forget'], ['apps', 'listeners', 'Apps using your mic', ''], ['apps', 'list', 'Where apps play', 'channel routing not in the mixer'],
    ['devices', 'output', 'You listen on', 'headphones speakers output'], ['devices', 'mic', 'Your mic', 'microphone input'], ['devices', 'mic_out', 'Send mic to', 'cable'],
    ['devices', 'stream_out', 'Send stream mix to', 'obs cable'], ['devices', 'cards', "SiR Audio's own sound devices", ''], ['look', 'accent', 'Accent colour', ''],
    ['look', 'device', 'This device', 'size keep the screen on export import'], ['mix', 'sides', 'Sides', 'left right balance'], ['mixer', 'master', 'Master', 'icon colour'], ['general', 'start', 'Start with Windows', ''],
  ]) add(by(id), title, card, more);
  return out;
}

function addChannel() {
  newcomers = new Set(bases());
  send({ t: 'add' });
}
/** A channel that was just made here is opened. */
function greet() {
  if (!newcomers) return;
  const id = bases().find(id => !newcomers.has(id));
  if (id) { newcomers = null; go(id, 'face'); }
}

// ---------------------------------------------------------------- Settings

const val = (id, k) => current(`set ${id} ${k}`, det[id][k]);
function put(id, k, v, down = false) {
  hold(`set ${id} ${k}`, v, down, v => ({ t: 'set', id, k, v }));
  refresh();
}
const on = f => { parts.push(f); return f; };

/** Draws a part again whenever what it depends on has changed. */
function watch(box, key, draw) {
  let old = null;
  on(() => {
    const now = JSON.stringify(key());
    if (now === old) return;
    old = now;
    box.replaceChildren(...[draw()].flat(3).filter(e => e != null));
  });
  return box;
}

const UNITS = {
  Percent: [v => Math.round(v * 100) + '%', .01], Decibels: [v => (v > 0 ? '+' : '') + v.toFixed(1) + ' dB', .1], Loudness: [v => Math.round(v) + ' dB', 1],
  Milliseconds: [v => Math.round(v) + ' ms', 1], Seconds: [v => v.toFixed(1) + ' s', .1],
};

/** Label, value and a slider. `log` spreads it out evenly to the ear. */
function knob({ label, get, set, min, max, step, show, usual, log }) {
  const part = v => log ? Math.log(v / min) / Math.log(max / min) : (v - min) / (max - min);
  const back = t => { const v = log ? min * (max / min) ** t : min + t * (max - min); return clamp(Number((Math.round(v / step) * step).toFixed(3)), min, max); };
  let grip = null;
  const f = slide({
    label, get: () => grip === null ? part(get()) : grip,
    set: (t, down) => { grip = down ? t : null; set(back(t), down); },
    reset: usual === undefined ? undefined : () => set(usual, false),
  });
  const num = el('span.val'), box = el('div.set.knob', {}, el('div.line', {}, el('span', {}, label), num), f);
  on(() => {
    const v = get();
    f.style.setProperty('--v', clamp(part(v), 0, 1));
    num.textContent = show(v);
    f.setAttribute('aria-valuenow', Math.round(part(v) * 100));
    f.setAttribute('aria-valuetext', show(v));
  });
  return box;
}

function toggleRow(label, hint, get, set) {
  const b = el('button.set.flip', { role: 'switch', onclick: act(() => set(!get())) }, el('span.grow', {}, label, hint ? el('small', {}, hint) : null), el('i.sw'));
  on(() => { b.setAttribute('aria-checked', get()); });
  return b;
}
function lever(label, get, set) {
  const b = el('button.lever', { role: 'switch', 'aria-label': label, onclick: act(() => set(!get())) }, el('i.sw'));
  on(() => b.setAttribute('aria-checked', get()));
  return b;
}

function pickRow(label, list, get, set) {
  const few = list.length <= 4;
  const buttons = list.map(o => el('button', { onclick: act(() => set(o.id)) }, o.label));
  const about = el('div.hint'), box = el(few ? 'div.seg' : 'div.chips', { role: 'group', 'aria-label': label || 'Choice' }, buttons);
  on(() => {
    const now = JSON.stringify(get());
    list.forEach((o, i) => press(buttons[i], JSON.stringify(o.id) === now));
    const o = list.find(o => JSON.stringify(o.id) === now);
    about.textContent = (o && o.hint) || '';
    about.hidden = !about.textContent;
  });
  return el('div.set', {}, box, about);
}

/** One line of the table, for a channel, the mic or the app. */
function setting(id, i) {
  const get = () => val(id, i.key), set = (v, down) => put(id, i.key, v, down);
  let e;
  if (i.kind === 'switch') e = toggleRow(i.label, i.hint, get, i.key === 'defaults' ? v => ask(v ? 'Use them as the Windows defaults?' : 'Stop using them as the defaults?', 'Sound can stop for a moment while Windows switches.', v ? 'Use them' : 'Stop using them', () => set(v)) : set);
  else if (i.kind === 'pick') e = pickRow(i.label, i.list, get, set);
  else {
    const [unit, step] = UNITS[i.unit];
    const show = i.key === 'denoise.voice' ? v => v < .005 ? 'Off' : unit(v) : unit;
    e = knob({ label: i.label, get, set, min: i.min, max: i.max, step, show, usual: i.usual });
    if (i.hint) e.append(el('div.hint', {}, i.hint));
  }
  if (i.when) {
    const not = i.when[0] === '!', k = not ? i.when.slice(1) : i.when;
    on(() => { const off = !val(id, k) !== not; e.classList.toggle('idle', off); e.inert = off; });
  }
  return e;
}

/** A box with a heading. `head` is its switch; without it the rest is hidden. */
function box({ card, glyph, title, hint, head, keep, full }, ...body) {
  const inside = el('div.inside', {}, body);
  const e = el('section.box' + (full ? '.full' : ''), { 'data-card': card, 'aria-label': title },
    el('div.top', {}, icon(hello.glyphs[glyph] || glyph), el('div.grow', {}, el('h2', {}, title), hint ? el('p', {}, hint) : null), head ? lever(title, head.get, head.set) : null), inside);
  if (!inside.childNodes.length) inside.hidden = true;
  if (head) on(() => { const o = !!head.get(); e.classList.toggle('dark', !o); if (!keep) inside.hidden = !o || !inside.childNodes.length; });
  return e;
}

function resetRow(differs, go, label = 'Reset') {
  const b = el('button.reset', { onclick: act(go) }, sign('undo'), label);
  on(() => { b.hidden = !differs(); });
  return b;
}

/** A whole card of the table. `extra` goes in front of its settings. */
function fromTable(kind, id, cid, extra = [], after = []) {
  const c = cardOf(kind, cid), first = c.items[0];
  const headed = first && first.key.endsWith('.on');
  const rest = headed ? c.items.slice(1) : c.items;
  const reset = () => {
    for (const i of rest) held.delete(`set ${id} ${i.key}`);
    send({ t: 'reset', id, k: cid });
  };
  return box({
    card: cid, glyph: c.glyph, title: c.title, hint: c.hint,
    head: headed ? { get: () => val(id, first.key), set: v => put(id, first.key, v) } : null,
  }, extra, rest.map(i => setting(id, i)), after,
  rest.some(i => i.kind === 'slide' || i.kind === 'pick') ? resetRow(() => rest.some(i => i.key !== 'gain' && val(id, i.key) !== i.usual || i.key === 'gain' && val(id, i.key) !== 0), reset) : null);
}

/** Cards in one or two columns. Each stays in its column, whatever unfolds. */
function columns(...cards) {
  cards = cards.flat(9).filter(Boolean);
  if (!dual) return el('div.columns', {}, cards);
  return el('div.columns.two', {}, [0, 1].map(n => el('div.columns', {}, cards.filter((_, i) => i % 2 === n))));
}

const button = (glyph, label, go, kind = '') => el('button.do' + kind, { onclick: act(go) }, sign(glyph), label);

/** A row that shows a choice and opens a list. */
function opener(get, open) {
  const i = icon(''), a = document.createTextNode(''), b = el('small');
  const e = el('button.row.opener', { onclick: act(open) }, i, el('span.grow', {}, a, b), sign('down'));
  on(() => { const v = get(); draw(i, v.glyph); a.data = v.label; b.textContent = v.about || ''; b.hidden = !v.about; e.classList.toggle('warned', !!v.warn); if (v.color) e.style.setProperty('--c', v.color); else e.style.removeProperty('--c'); });
  return e;
}

function volumeRow(of, label) {
  const f = volume({ of }, false), num = el('span.val'), i = icon('');
  const key = el('button.key', { onclick: act(() => mute(of)), }, i);
  const e = el('div.set.loud', {}, el('div.grow', {}, el('div.line', {}, el('span', {}, label), num), f.box), key);
  on(() => {
    const t = find(of);
    if (!t) return;
    const v = f.update(), off = muted(of);
    e.classList.toggle('off', off);
    num.textContent = off ? 'Muted' : percent(v);
    draw(i, hello.glyphs[t.mic ? off ? 'micoff' : 'mic' : off ? 'muted' : 'sound']);
    press(key, off, `Mute ${t.name}`);
  });
  return e;
}

// ---------------------------------------------------------------- Equalizer

const RATE = 48000, FAR = 18;
const along = f => Math.log(f / 20) / Math.log(1000), pitch = t => 20 * 1000 ** t;
const hz = f => f >= 10000 ? (f / 1000).toFixed(1) + ' kHz' : f >= 1000 ? (f / 1000).toFixed(2) + ' kHz' : Math.round(f) + ' Hz';

/** The same filters as in the app, from the RBJ audio cookbook. */
function filter(kind, freq, gain, q) {
  const w = 2 * Math.PI * clamp(freq, 10, RATE * .49) / RATE, sin = Math.sin(w), cos = Math.cos(w);
  const alpha = sin / (2 * clamp(q, .1, 20)), a = 10 ** (gain / 40);
  switch (kind) {
    case 'Peak': return [1 + alpha * a, -2 * cos, 1 - alpha * a, 1 + alpha / a, -2 * cos, 1 - alpha / a];
    case 'LowShelf': case 'HighShelf': {
      const s = 2 * Math.sqrt(a) * alpha, d = kind === 'LowShelf' ? 1 : -1, c = d * cos;
      return [a * (a + 1 - (a - 1) * c + s), d * 2 * a * (a - 1 - (a + 1) * c), a * (a + 1 - (a - 1) * c - s), a + 1 + (a - 1) * c + s, d * -2 * (a - 1 + (a + 1) * c), a + 1 + (a - 1) * c - s];
    }
    case 'LowCut': { const k = (1 + cos) / 2; return [k, -2 * k, k, 1 + alpha, -2 * cos, 1 - alpha]; }
    case 'HighCut': { const k = (1 - cos) / 2; return [k, 2 * k, k, 1 + alpha, -2 * cos, 1 - alpha]; }
    default: return [1, -2 * cos, 1, 1 + alpha, -2 * cos, 1 - alpha];
  }
}
function response(on, bands, bass, voice, treble) {
  if (!on) return () => 0;
  const gains = k => k === 'Peak' || k.endsWith('Shelf');
  const list = [...bands, [true, 'LowShelf', 110, bass, Math.SQRT1_2], [true, 'Peak', 2200, voice, .7], [true, 'HighShelf', 7000, treble, Math.SQRT1_2]]
    .filter(b => b[0] && !(gains(b[1]) && Math.abs(b[3]) < .01)).map(b => filter(b[1], b[2], b[3], b[4]));
  return f => {
    const w = 2 * Math.PI * f / RATE, c1 = Math.cos(w), c2 = Math.cos(2 * w), s1 = Math.sin(w), s2 = Math.sin(2 * w);
    const size = (a, b, c) => (a + b * c1 + c * c2) ** 2 + (b * s1 + c * s2) ** 2;
    return list.reduce((sum, k) => sum + 10 * Math.log10(Math.max(size(k[0], k[1], k[2]) / size(k[3], k[4], k[5]), 1e-12)), 0);
  };
}

const bandsOf = id => det[id].bands.map((b, n) => current(`band ${id} ${n}`, b));
function setBand(id, n, change, down = false) {
  const b = [...bandsOf(id)[n]];
  for (const k in change) b[{ on: 0, kind: 1, freq: 2, gain: 3, q: 4 }[k]] = change[k];
  hold(`band ${id} ${n}`, b, down, b => ({ t: 'band', id, n, on: b[0], kind: b[1], freq: b[2], gain: b[3], q: b[4] }));
  refresh();
}

let band = 5;
function equalizer(id, kind) {
  const c = cardOf(kind, 'eq'), eqOn = () => val(id, 'eq.on');
  const gains = b => hello.bands.find(k => k.id === b[1]).gain;
  const canvas = el('canvas', { 'aria-hidden': 'true' }), plot = el('div.plot', {}, canvas);
  const L = 30, R = 10, T = 10, B = 20;
  const room = () => ({ w: plot.clientWidth - L - R, h: plot.clientHeight - T - B });
  const spot = (b, r) => [L + r.w * along(b[2]), T + r.h * (.5 - (gains(b) ? b[3] : 0) / FAR / 2)];
  const dots = det[id].bands.map((_, n) => {
    const d = el('button.dot', { 'aria-label': `Band ${n + 1}`, onclick: () => { band = n; refresh(); } }, el('i', {}, String(n + 1)));
    drag(d, {
      start: () => { band = n; refresh(); return { b: bandsOf(id)[n], moved: false }; },
      move: (g, dx, dy) => {
        if (viewer || (!g.moved && Math.hypot(dx, dy) < 5)) return;
        if (!g.moved && !eqOn()) put(id, 'eq.on', true);
        g.moved = true;
        const r = room(), f = pitch(clamp(along(g.b[2]) + dx / r.w, 0, 1));
        g.last = { on: true, freq: f < 100 ? Math.round(f * 10) / 10 : Math.round(f) };
        if (gains(g.b)) g.last.gain = Math.round(clamp(g.b[3] - dy / r.h * 2 * FAR, -FAR, FAR) * 10) / 10;
        setBand(id, n, g.last, true);
      },
      end: g => { if (g.last) setBand(id, n, g.last, false); },
    });
    d.addEventListener('keydown', e => {
      const by = { ArrowUp: [0, .5], ArrowDown: [0, -.5], ArrowRight: [.01, 0], ArrowLeft: [-.01, 0] }[e.key], b = bandsOf(id)[n];
      if (!by || viewer) return;
      e.preventDefault();
      setBand(id, n, by[1] ? gains(b) ? { gain: clamp(b[3] + by[1], -FAR, FAR) } : {} : { freq: Math.round(pitch(clamp(along(b[2]) + by[0], 0, 1))) });
    });
    return d;
  });
  plot.append(...dots);
  const paint = () => {
    const r = room();
    if (r.w < 20) return;
    const q = devicePixelRatio || 1, W = plot.clientWidth, H = plot.clientHeight;
    if (canvas.width !== Math.round(W * q) || canvas.height !== Math.round(H * q)) { canvas.width = Math.round(W * q); canvas.height = Math.round(H * q); }
    const g = canvas.getContext('2d'), bands = bandsOf(id), color = eqOn() ? find(id).color : palette.faint;
    g.setTransform(q, 0, 0, q, 0, 0);
    g.clearRect(0, 0, W, H);
    g.font = '500 11px Barlow, sans-serif';
    const y = db => T + r.h * (.5 - clamp(db / FAR, -1.05, 1.05) / 2), x = f => L + r.w * along(f);
    g.lineWidth = 1;
    g.fillStyle = palette.faint;
    g.strokeStyle = palette.line;
    g.textAlign = 'right';
    g.textBaseline = 'middle';
    const rule = (a, b, c, d) => { g.beginPath(); g.moveTo(a, b); g.lineTo(c, d); g.stroke(); };
    for (const db of [-12, -6, 0, 6, 12]) { g.globalAlpha = db ? .5 : 1; rule(L, y(db), L + r.w, y(db)); g.globalAlpha = 1; g.fillText((db > 0 ? '+' : '') + db, L - 6, y(db)); }
    g.textAlign = 'center';
    g.textBaseline = 'top';
    for (const [f, name] of [[50, '50'], [100, '100'], [200, '200'], [500, '500'], [1000, '1k'], [2000, '2k'], [5000, '5k'], [10000, '10k']]) { g.globalAlpha = .5; rule(x(f), T, x(f), T + r.h); g.globalAlpha = 1; g.fillText(name, x(f), T + r.h + 6); }
    const db = response(eqOn(), bands, val(id, 'eq.bass'), val(id, 'eq.voice'), val(id, 'eq.treble')), look = det.app.graph;
    g.fillStyle = g.strokeStyle = color;
    if (look === 'Bars' || look === 'Spectrum') {
      const w = r.w / 31;
      g.globalAlpha = .7;
      for (let i = 0; i < 31; i++) { const top = y(db(pitch((i + .5) / 31))); g.fillRect(L + i * w + w * .18, Math.min(top, y(0)) - 1, w * .64, Math.abs(top - y(0)) + 2); }
      g.globalAlpha = 1;
    } else {
      const line = [];
      for (let i = 0; i <= r.w; i += 2) line.push([L + i, y(db(pitch(i / r.w)))]);
      const trace = () => line.forEach((p, i) => i ? g.lineTo(...p) : g.moveTo(...p));
      if (look === 'Filled') { g.globalAlpha = .16; g.beginPath(); g.moveTo(L, y(0)); line.forEach(p => g.lineTo(...p)); g.lineTo(L + r.w, y(0)); g.fill(); g.globalAlpha = 1; }
      g.lineWidth = 2;
      g.beginPath(); trace(); g.stroke();
    }
    bands.forEach((b, n) => {
      const [a, c] = spot(b, r);
      dots[n].style.left = a + 'px';
      dots[n].style.top = c + 'px';
      dots[n].classList.toggle('on', n === band);
      dots[n].classList.toggle('pale', !b[0] || !eqOn());
      dots[n].setAttribute('aria-label', `Band ${n + 1}, ${hz(b[2])}, ${b[3].toFixed(1)} dB`);
    });
  };
  on(paint);
  new ResizeObserver(paint).observe(plot);

  const b = () => bandsOf(id)[band], title = el('b');
  on(() => { title.textContent = `Band ${band + 1}`; });
  const turnTo = d => () => { band = (band + d + det[id].bands.length) % det[id].bands.length; refresh(); };
  const kinds = opener(() => ({ glyph: hello.glyphs.eq, label: hello.bands.find(k => k.id === b()[1]).label }), () => choice('Type of band', hello.bands.map(k => ({ label: k.label, glyph: hello.glyphs.eq, on: k.id === b()[1], go: () => setBand(id, band, { kind: k.id }) }))));
  const gain = knob({ label: 'Gain', get: () => b()[3], set: (v, d) => setBand(id, band, { gain: v }, d), min: -FAR, max: FAR, step: .1, show: UNITS.Decibels[0], usual: 0 });
  on(() => { const off = !gains(b()); gain.classList.toggle('idle', off); gain.inert = off; });
  const detail = el('div.band', {},
    el('div.bandtop', {}, el('button.key', { onclick: turnTo(-1), 'aria-label': 'Band before' }, sign('left')), title, el('button.key', { onclick: turnTo(1), 'aria-label': 'Next band' }, sign('right')), kinds, lever('Band on', () => b()[0], v => setBand(id, band, { on: v }))),
    el('div.trio', {},
      knob({ label: 'Frequency', get: () => b()[2], set: (v, d) => setBand(id, band, { freq: v }, d), min: 20, max: 20000, step: 1, show: hz, log: true }), gain,
      knob({ label: 'Width (Q)', get: () => b()[4], set: (v, d) => setBand(id, band, { q: v }, d), min: .2, max: 12, step: .01, show: v => v.toFixed(2), log: true, usual: 1 })));
  const preset = opener(() => ({ glyph: hello.glyphs.preset, label: find(id).preset || 'Flat', about: 'Preset' }), () => presets(id));
  const quick = c.items.slice(1).map(i => setting(id, i));
  const wipe = () => { for (const k of [...held.keys()]) if (k.startsWith(`band ${id} `) || k.startsWith(`set ${id} eq.`)) held.delete(k); send({ t: 'reset', id, k: 'eq' }); };
  return box({ card: 'eq', glyph: c.glyph, title: c.title, hint: c.hint, full: true, keep: true, head: { get: eqOn, set: v => put(id, 'eq.on', v) } },
    preset, plot, detail, el('div.trio.quick', {}, quick), resetRow(() => find(id).preset !== 'Flat', wipe, 'Back to flat'));
}

// ---------------------------------------------------------------- Channels and the mic

/** Icon and colour, for a channel, the mic or Master. */
function face(of) {
  const now = () => find(of), own = of === 'mic' || of === 'master';
  const colours = el('div.chips.colours'), glyphs = el('div.icons');
  watch(colours, () => now().raw, () => hello.colors.map(c => {
    const o = JSON.stringify(c) === JSON.stringify(now().raw);
    const b = el('button.swatch' + (o ? '.on' : ''), { 'aria-pressed': String(o), 'aria-label': 'Colour ' + c.join(' '), onclick: act(() => send({ t: 'color', id: of, v: c })) });
    b.style.setProperty('--s', rgb(c));
    return b;
  }));
  watch(glyphs, () => now().icon, () => hello.choices.map(([key, name, glyph]) => el('button' + (glyph === now().icon ? '.on' : ''), { 'aria-label': name, title: name, 'aria-pressed': String(glyph === now().icon), onclick: act(() => send({ t: 'icon', id: of, v: key })) }, icon(glyph))));
  return [el('h3', {}, 'Colour'), colours, el('h3', {}, 'Icon'), glyphs,
    own ? el('div.actions', {}, button('undo', 'Use the usual ones again', () => { send({ t: 'icon', id: of, v: null }); send({ t: 'color', id: of, v: null }); })) : null];
}

function identity(id) {
  const name = el('input', { type: 'text', maxlength: 32, 'aria-label': 'Name', enterkeyhint: 'done', onchange: () => { const v = name.value.trim(); if (v && can()) send({ t: 'name', id, v }); else name.value = find(id).name; }, onkeydown: e => { if (e.key === 'Enter') name.blur(); } });
  on(() => { if (document.activeElement !== name) name.value = find(id).name; name.readOnly = viewer; });
  const place = () => bases().indexOf(id), shift = d => () => send({ t: 'move', id, to: clamp(place() + d, 0, bases().length - 1) });
  return box({ card: 'face', glyph: 'edit', title: 'Name, icon and colour' }, name, face(id), el('div.actions', {},
    button('left', 'Move left', shift(-1)), button('right', 'Move right', shift(1)),
    button('copy', 'Duplicate', () => { newcomers = new Set(bases()); send({ t: 'copy', id }); }),
    button('remove', 'Remove', () => ask(`Remove ${find(id).name}?`, 'Its settings are gone for good. Its apps go to the channel for new apps.', 'Remove it', () => { go(wide ? 'mixer' : ''); send({ t: 'remove', id }); }), '.bad')));
}

const CARD_TEXT = { on: n => `In Windows as ${n}`, off: n => `${n} is in Windows while the mixer is on.`, coming: n => `Adding ${n} to Windows…`, failed: n => `Windows didn't take ${n}. The mixer works without it.` };
function cardLine(id) {
  const c = det.app.cards[id];
  if (!det.app.cards_on) return ['info', 'Sound devices are turned off on the PC.'];
  if (!det.app.driver) return ['info', 'The sound device driver isn’t installed on the PC.'];
  if (!c) return ['info', 'Turned off on the PC.'];
  return [c[1] === 'on' ? 'check' : c[1] === 'failed' ? 'warn' : 'info', CARD_TEXT[c[1]](c[0])];
}
const statusLine = key => watch(el('div.status'), key, () => { const [g, t] = key(); return [icon(hello.glyphs[g]), el('span', {}, t)]; });

const ownCard = id => box({ card: 'device', glyph: 'card', title: 'Own sound device', hint: id === 'mic' ? 'Your treated voice as a microphone in Windows. Choose it in Discord, OBS and games.' : 'Its own output in Windows. Choose it in an app, and that app always plays into this channel.' }, statusLine(() => cardLine(id)));

const resetAll = id => el('div.actions.last', {}, button('undo', 'Reset all sound settings', () => ask(`Reset the sound of ${find(id).name}?`, 'Equalizer and effects go back to the standard. Name, icon, volume and apps stay.', 'Reset it', () => { held.clear(); send({ t: 'reset', id, k: 'all' }); }), '.bad'));

function channelPage(id) {
  const c = cardOf('strip', 'volume');
  return [equalizer(id, 'strip'), columns(
    box({ card: 'volume', glyph: c.glyph, title: c.title, hint: c.hint }, volumeRow(id, 'Volume'), state.stream ? volumeRow('s:' + id, 'Volume for your stream') : null, setting(id, c.items[0])),
    ...['spatial', 'smart', 'compressor', 'denoise', 'gate'].map(k => fromTable('strip', id, k)),
    box({ card: 'apps', glyph: 'app', title: 'Apps in this channel', hint: 'Tap an app to move it.' },
      watch(el('div.list'), () => [det.app.apps.filter(a => a.to === id), faces()], () => {
        const l = det.app.apps.filter(a => a.to === id);
        return l.length ? l.map(appRow) : el('div.hint', {}, 'No app is in here right now.');
      }),
      el('div.actions', {}, button('add', 'Bring an app here', () => {
        const l = det.app.apps.filter(a => a.to !== id);
        if (!l.length) return note('No other app has played sound yet');
        choice(`Bring an app to ${find(id).name}`, l.map(a => ({ label: a.name, about: whereName(a.to), glyph: hello.glyphs.app, go: () => send({ t: 'app', exe: a.exe, v: id }) })));
      }))),
    ownCard(id), identity(id)), resetAll(id)];
}

function micPage() {
  const id = 'mic', lvl = el('div.gatelevel', { 'aria-hidden': 'true' }, el('i'));
  gateBar = lvl;
  const strength = el('div.hint');
  on(() => {
    const a = val(id, 'denoise.amount');
    strength.textContent = a >= .995 ? 'No limit: nothing of the original sound is mixed back in.' : `Noise gets at most ${Math.round(-20 * Math.log10(Math.max(1 - a, 1e-6)))} dB quieter, because some of the original sound stays in.`;
  });
  const now = () => state.mic.noise;
  const quick = pickRow('Preset', hello.noise.map(n => ({ id: n, label: n })), () => current('noise', now()), v => {
    for (const k of [...held.keys()]) if (k.startsWith('set mic denoise.')) held.delete(k);
    hold('noise', v, false, v => ({ t: 'noise', v }));
    refresh();
  });
  const noise = fromTable('voice', id, 'denoise', quick);
  // Next to the slider it explains.
  noise.querySelector('.knob').append(strength);
  return [equalizer(id, 'voice'), columns( noise,
    fromTable('voice', id, 'input', deviceRow('mic')),
    fromTable('voice', id, 'send', [deviceRow('mic_out'), volumeRow('mic', 'Volume'), state.stream ? volumeRow('s:mic', 'Volume for your stream') : null]),
    fromTable('voice', id, 'reduction'), fromTable('voice', id, 'gate', [], lvl), fromTable('voice', id, 'compressor'), fromTable('voice', id, 'smart'), fromTable('voice', id, 'sidetone'),
    listeners(), ownCard(id), box({ card: 'face', glyph: 'edit', title: 'Icon and colour' }, face('mic'))), resetAll(id)];
}
let gateBar = null;
function gateLevel([level, open]) {
  if (!gateBar || !gateBar.isConnected) return;
  gateBar.firstChild.style.width = level + '%';
  gateBar.classList.toggle('open', open);
}

// ---------------------------------------------------------------- Apps, ChatMix and devices

const whereName = to => to ? (find(to) || { name: '' }).name : 'Not in the mixer';
const places = (now, go) => [...state.channels.map(c => ({ label: c.name, glyph: c.icon, color: rgb(c.color), on: c.id === now, go: () => go(c.id) })), { label: 'Not in the mixer', about: 'Plays straight to Windows, as if SiR Audio weren’t there.', glyph: hello.glyphs.out, on: !now, go: () => go(null) }];

function appRow(a) {
  const t = a.to && find(a.to);
  return el('button.row', { onclick: act(() => choice(`Where should ${a.name} play?`, places(a.to, v => send({ t: 'app', exe: a.exe, v })))), c: t ? t.color : undefined },
    icon(t ? t.icon : hello.glyphs.out), el('span.grow', {}, a.name, el('small', {}, a.stuck ? 'This app picks its own output and can’t be moved. Change it in the app.' : `${whereName(a.to)}${a.on ? ', playing now' : ''}`)), sign('down'));
}

const listeners = () => box({ card: 'listeners', glyph: 'mic', title: 'Apps using your mic' }, watch(el('div.list'), () => det.app.listeners, () => det.app.listeners.length ? det.app.listeners.map(a =>
  el('div.row' + (a.direct ? '.warned' : ''), {}, icon(hello.glyphs[a.direct ? 'warn' : 'mic']), el('span.grow', {}, a.name, el('small', {}, a.direct ? 'Uses the mic directly, so without your effects. Choose SiR Mic in that app.' : a.on ? 'Listening now' : 'Open, but not listening')))) : el('div.hint', {}, 'No app is using it right now.')));

const appsPage = () => columns(
  box({ card: 'list', glyph: 'app', title: 'Where apps play', hint: 'Tap an app to move it to another channel.' }, watch(el('div.list'), () => [det.app.apps, faces()], () => det.app.apps.length ? det.app.apps.map(appRow) : el('div.hint', {}, 'No app has played sound yet.'))),
  box({ card: 'rest', glyph: 'drop', title: 'New apps go to', hint: 'Discord and similar start in Chat; browsers and music players start in Media.' },
    opener(() => { const t = det.app.rest && find(det.app.rest); return { glyph: t ? t.icon : hello.glyphs.out, color: t && t.color, label: whereName(det.app.rest) }; }, () => choice('New apps go to', places(det.app.rest, v => send({ t: 'rest', v })))),
    resetRow(() => det.app.learned > 0, () => ask('Forget where apps were moved?', 'Every app goes back to its usual channel.', 'Forget it', () => send({ t: 'unlearn' })), 'Forget where I moved apps')),
  listeners());

function mixPage() {
  const spec = { kind: 'mix' }, tile = el('div.tile.mixbig'), made = MAKE.mix(spec, tile);
  on(() => made.update());
  const side = c => () => current('side ' + c.id, (state.channels.find(x => x.id === c.id) || { side: 0 }).side || 0);
  return columns(
    box({ card: 'mix', glyph: 'mix', title: 'ChatMix', hint: 'Slide towards the side you want to hear more of. Double-tap to centre.' }, tile),
    box({ card: 'sides', glyph: 'mix', title: 'Sides', hint: 'Which channels each end of ChatMix belongs to. The others aren’t changed by it.' }, state.channels.map(c =>
      el('div.sides', { c: rgb(c.color) }, icon(c.icon), el('span.grow', {}, c.name), pickRow(c.name, [{ id: -1, label: 'Left' }, { id: 0, label: 'Neither' }, { id: 1, label: 'Right' }], side(c), v => { hold('side ' + c.id, v, false, v => ({ t: 'side', id: c.id, v })); refresh(); })))));
}

const DEVICES = {
  output: ['output', 'You listen on', 'Your headphones or speakers.', 'Choose an output'],
  mic: ['mic', 'Your mic', 'The microphone you speak into.', 'None'],
  mic_out: ['send', 'Send mic to', 'Only needed without SiR Mic: a virtual cable that apps use as their microphone.', 'Not sent'],
  stream_out: ['stream', 'Send stream mix to', 'Only needed without SiR Stream: a virtual cable, or another output, that OBS records.', 'Not sent'],
  spare: ['spare', 'Spare output', "Only needed without our own sound devices: any output you don't listen on, such as a monitor without speakers. Apps play into it, muted, and the mixer picks the sound up from there.", 'Choose an output'],
};
function deviceRow(k) {
  const [glyph, title, , none] = DEVICES[k], list = () => k === 'mic' ? det.app.inputs : det.app.outputs, now = () => det.app.devices[k];
  return opener(() => {
    const d = now(), gone = d && list().length && !list().some(l => l[0] === d[0]);
    return { glyph: hello.glyphs[glyph], label: d ? d[1] : none, about: gone ? 'Unplugged' : '', warn: gone };
  }, () => {
    const change = (v, name) => () => ask(`${title}: ${name}?`, k === 'mic' ? 'Others can’t hear you for a moment while it switches.' : 'Sound can stop for a moment while it switches.', 'Switch', () => send({ t: 'device', k, v }));
    const all = list().map(l => ({ label: l[1], glyph: hello.glyphs[glyph], on: now() && now()[0] === l[0], go: change(l[0], l[1]) }));
    if (k !== 'output' && k !== 'spare') all.push({ label: none, glyph: hello.glyphs.out, on: !now(), go: change(null, none) });
    choice(title, all);
  });
}
function devicesPage() {
  const list = ['output', ...det.app.own ? [] : ['spare'], 'mic', 'mic_out', 'stream_out'];
  return [
    watch(el('div'), () => det.app.problem, () => det.app.problem ? el('div.status.warned', {}, icon(hello.glyphs.warn), el('span', {}, det.app.problem)) : null),
    columns(
      ...list.map(k => box({ card: k, glyph: DEVICES[k][0], title: DEVICES[k][1], hint: DEVICES[k][2] }, deviceRow(k))),
      fromTable('app', 'app', 'defaults', [], watch(el('div'), () => det.app.left && val('app', 'defaults'), () => det.app.left && val('app', 'defaults') ? [
        el('div.status.warned', {}, icon(hello.glyphs.warn), el('span', {}, 'You or another program chose another Windows default, so it was left alone.')),
        button('undo', 'Use ours again', () => ask('Use ours again?', 'Sound can stop for a moment while Windows switches.', 'Use ours', () => send({ t: 'retake' })))] : null)),
      box({ card: 'cards', glyph: 'card', title: "SiR Audio's own sound devices", hint: 'One for every channel, in Windows while the mixer is on. Turn them on or off on the PC.' },
        watch(el('div.list'), () => [det.app.cards, det.app.cards_on, det.app.driver, faces()], () => [...state.channels.map(c => [c.id, c.name, c.icon, rgb(c.color)]), ['mic', 'Mic', find('mic').icon, find('mic').color], ['stream', 'Stream mix', hello.glyphs.stream]].map(([id, name, glyph, color]) =>
          el('div.row', { c: color }, icon(glyph), el('span.grow', {}, name, el('small', {}, cardLine(id)[1]))))))),
  ];
}

// ---------------------------------------------------------------- Mixer

function mixerExtras() {
  const tile = el('div.tile.powertile'), made = MAKE.power({ kind: 'power' }, tile);
  on(() => made.update());
  setTimeout(() => made.fit());
  return columns(
    box({ card: 'power', glyph: 'power', title: 'Mixer' }, tile, el('div.actions', {}, button('add', 'Add a channel', addChannel))),
    fromTable('app', 'app', 'stream'),
    box({ card: 'master', glyph: find('master').icon, title: 'Master' }, face('master')));
}
function mixerTop() {
  if (!state.stream) return null;
  return pickRow('Which volumes', [{ id: '', label: 'What you hear' }, { id: 's:', label: 'Your stream' }], () => ear, v => { ear = v; build(); });
}

// ---------------------------------------------------------------- Appearance and general

function lookPage() {
  const mine = el('div.inside');
  // Only for this phone or tablet, so not part of the table.
  watch(mine, () => layout.look, () => deviceLook());
  const accent = watch(el('div'), () => [det.app.accent, det.app.theme, det.app.style], () => {
    const theme = hello.themes.find(t => t.id === det.app.theme), own = theme.styles[det.app.style].accent;
    return [el('h3', { 'data-card': 'accent' }, 'Accent colour'), chips([[null, "The theme's own", own], ...hello.colors.map(c => [c, 'Colour ' + c.join(' '), rgb(c)])], det.app.accent, act(v => send({ t: 'accent', v })), true)];
  });
  const looks = ['theme', 'style', 'icons', 'bars', 'graph'];
  const plain = () => looks.every(k => { const i = cardOf('app', k).items[0]; return val('app', i.key) === i.usual; }) && !det.app.accent;
  return [
    el('h2.part', {}, 'SiR Audio on the PC'),
    columns( fromLook('theme', accent), ...looks.slice(1).map(k => fromLook(k)), popupCard()),
    resetRow(() => !plain(), () => { for (const k of looks) held.delete('set app ' + k); send({ t: 'reset', id: 'app', k: 'looks' }); }, 'Back to the standard look'),
    el('h2.part', {}, `This device: ${hello.name}`),
    el('section.box.full', { 'data-card': 'device' }, el('div.top', {}, sign('phone'), el('div.grow', {}, el('h2', {}, 'This device'), el('p', {}, 'Looks like the app unless you choose something else. Only for this phone, tablet or browser.'))), mine),
  ];
}
function fromLook(k, extra) {
  const c = cardOf('app', k);
  return box({ card: k, glyph: c.glyph, title: c.title, hint: c.hint }, setting('app', c.items[0]), extra);
}

const SPOTS = [['Top left', 'Top', 'Top right'], ['Left', 'Centre', 'Right'], ['Bottom left', 'Bottom', 'Bottom right']];
function popupCard() {
  const c = cardOf('app', 'popup');
  const at = () => current('spot', det.app.spot);
  const screen = el('div.screen', { role: 'group', 'aria-label': 'Place on the screen' }, SPOTS.flatMap((r, y) => r.map((name, x) => {
    const b = el('button', { 'aria-label': name, title: name, onclick: act(() => { hold('spot', [x, y], false, () => ({ t: 'spot', x, y })); refresh(); send({ t: 'show' }); }) }, el('i'));
    on(() => { const s = at(); press(b, !!s && s[0] === x && s[1] === y); });
    return b;
  })));
  const free = el('div.hint', {}, 'It was dragged to a place of its own on the PC. Tap a place to move it.');
  on(() => { free.hidden = !!at(); });
  const label = () => { const s = det.app.screens.find(s => s[0] === det.app.screen); return !det.app.screen ? 'The screen in use' : s ? s[1] : 'Not connected, so the one in use'; };
  const which = opener(() => ({ glyph: hello.glyphs.screen, label: label() }), () => choice('Which screen', [['', 'The screen in use'], ...det.app.screens].map(s => ({ label: s[1], glyph: hello.glyphs.screen, on: (det.app.screen || '') === s[0], go: () => { send({ t: 'screen', v: s[0] || null }); send({ t: 'show' }); } }))));
  return box({ card: 'popup', glyph: c.glyph, title: c.title, hint: c.hint, head: { get: () => val('app', 'popup.on'), set: v => put('app', 'popup.on', v) } },
    screen, free, which, setting('app', c.items[1]), el('div.actions', {}, button('play', 'Show it', () => send({ t: 'show' }))),
    resetRow(() => { const s = at(); return !s || s[0] !== 1 || s[1] !== 2 || !!det.app.screen || val('app', 'popup.seconds') !== c.items[1].usual; }, () => { held.delete('set app popup.seconds'); held.delete('spot'); send({ t: 'reset', id: 'app', k: 'popup' }); }));
}

function generalPage() {
  const where = el('div.hint');
  on(() => { where.hidden = !val('app', 'tray.start'); where.textContent = val('app', 'tray.minimize') ? 'It starts in the tray, without a window. Click the icon there to open it.' : 'It starts in the taskbar.'; });
  const auto = toggleRow('Start with Windows', '', () => current('auto', det.app.autostart), v => { hold('auto', v, false, v => ({ t: 'autostart', v })); held.get('auto').until = Date.now() + 2500; refresh(); });
  const news = watch(el('div'), () => det.app.news, () => det.app.news ? el('div.status', {}, icon(hello.glyphs.info), el('span', {}, `Version ${det.app.news} is available. Install it on the PC.`)) : el('div.hint', {}, `The PC has version ${hello.version}.`));
  return columns( fromTable('app', 'app', 'start', [], [where, auto]), fromTable('app', 'app', 'updates', [], news), fromTable('app', 'app', 'log'),
    box({ card: 'pc', glyph: 'devices', title: 'Only on the PC', hint: 'For safety, or because they need its keyboard: pairing and the dashboard itself, the firewall, installing updates, keyboard shortcuts, sharing presets as text, the log folder, and adding or removing the sound devices.' }));
}

// ---------------------------------------------------------------- Putting it together

const PAGES = { mix: mixPage, apps: appsPage, mic: micPage, devices: devicesPage, look: lookPage, general: generalPage };

function buildPanel() {
  const top = main.scrollTop;
  gateBar = null;
  waiting = !!at && (!det.app || (isSound(at) && !det[at]));
  if (waiting) return main.replaceChildren(el('div.empty', {}, 'One moment…'));
  if (!at) {
    const n = navigation();
    on(n.update);
    main.replaceChildren(n.e);
  } else {
    const page = el('div.panel', {}, ...[(PAGES[at] || (() => channelPage(at)))()].flat().filter(Boolean));
    if (isSound(at)) on(() => { const t = find(at); if (t) { page.style.setProperty('--c', t.color); page.style.setProperty('--ink-c', t.ink); } });
    main.replaceChildren(page);
  }
  parts.forEach(p => p());
  gather();
  main.scrollTop = top;
  lightUp();
}

begin();
