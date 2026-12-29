'use strict';
// The sections of Advanced mode: the app's own settings, drawn from the table
// that comes with `hello`. Tiles and everything shared live in app.js.

const usualCards = { strip: () => hello.strip, voice: () => hello.voice, app: () => hello.app };
const cardOf = (kind, id) => usualCards[kind]().find(c => c.id === id);
const isMic = id => id === 'mic' || id[0] === 'v';
const isAdded = id => /^v\d+$/.test(id);
const isSound = id => id === 'mic' || /^[cv]\d+$/.test(id);
/** Those a channel or an added mic can be moved among. */
const bases = () => state.channels.map(c => c.id);
/** Two buttons that move a strip in the mixer. */
const movers = id => { const shift = d => () => send({ t: 'move', id, to: clamp(state.order.indexOf(id) + d, 0, state.order.length - 1) }); return [button('left', 'Move left', shift(-1)), button('right', 'Move right', shift(1))]; };
const everyone = () => [...bases(), ...state.mics.map(m => m.id)];
/** An added mic is made from other things than a microphone. */
const voiceCards = id => id === 'mic' ? hello.voice : hello.voice.filter(c => c.id !== 'input' && c.id !== 'send');

/** False on a device that may only look. Says so. */
function can() {
  if (viewer) note('This device can only look');
  return !viewer;
}
/** Names, icons and colours, for lists that show them. */
const faces = () => [...state.channels, state.mic, ...state.mics].map(c => [c.id, c.name, c.icon, c.color]);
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
    { id: 'sounds', name: 'Soundboard', glyph: g.board, live: () => playing.size > 0 },
    { id: 'voices', name: 'Voice changer', glyph: g.changer, live: () => wornBy('mic').on || state.mics.some(m => m.worn.on) },
    { id: 'mix', name: 'ChatMix', glyph: g.mix },
    { id: 'apps', name: 'Apps', glyph: g.app },
    { id: 'tiles', name: 'My pages', glyph: g.edit, about: 'Tiles of your own' },
    { head: 'Channels' },
    ...state.channels.map(c => ({ id: c.id, name: c.name, glyph: c.icon, color: rgb(c.color), sound: true })),
    { head: 'Microphones' },
    { id: 'mic', name: 'Microphone', glyph: find('mic').icon, color: find('mic').color, sound: true },
    ...state.mics.map(m => ({ id: m.id, name: m.name, glyph: m.icon, color: rgb(m.color), sound: true })),
    { head: 'Settings' },
    { id: 'general', name: 'General', glyph: g.gear },
    { id: 'devices', name: 'Devices', glyph: g.output },
    { id: 'look', name: 'Appearance', glyph: g.looks },
    { id: 'popup', name: 'Pop-up', glyph: g.screen },
  ];
}
const sectionName = () => (inside() || sections().find(s => s.id === at) || { name: 'SiR Audio' }).name;

let seeking = '', newcomers = null, waiting = false, spotlight = '';

/** Opens a section, and scrolls to one of its cards. */
function go(id, card = '') {
  // The pop-up belongs to Appearance, but can be found on its own.
  if (id === 'popup') { id = 'look'; card = 'popup'; }
  if (!wide && id && id === above()) return turn(id);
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
addEventListener('popstate', () => { if (state && hello && !simple() && !wide && at) { closeSheet(); if (editing) { editing = null; } spotlight = ''; const up = above(); if (up) history.pushState({ inside: true }, ''); turn(up); } });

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
    if (s.card === undefined) updates.push(() => { const here = s.id === (above() || at); b.classList.toggle('here', here); b.setAttribute('aria-current', here ? 'page' : 'false'); });
    if (s.live) { off.className = 'livedot'; updates.push(() => { off.hidden = !s.live(); }); }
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
    } else list.replaceChildren(...sections().map(s => s.head ? el('h3', {}, s.head) : entry(s)), el('button.do.newchannel', { onclick: act(addChannel) }, sign('add'), 'Add a channel'), el('button.do.newchannel', { onclick: act(addMic) }, sign('add'), 'Add a mic'));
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
  const homes = { sounds: 'sounds', duck: 'sounds', stream: 'mixer', defaults: 'devices', start: 'general', updates: 'general', log: 'general' };
  const all = sections().filter(s => s.id), by = id => all.find(s => s.id === id);
  for (const s of all) {
    add(s, s.name, '');
    if (!s.sound) continue;
    add(s, s.id === 'mic' ? 'Icon and colour' : 'Name, icon and colour', 'face', 'rename duplicate remove move');
    for (const c of isMic(s.id) ? voiceCards(s.id) : hello.strip) add(s, c.title, c.id, c.items.map(i => i.label + (i.list || []).map(o => ' ' + o.label)).join(' ') + (c.id === 'eq' ? ' preset band' : ''));
    if (isAdded(s.id)) { add(s, 'Made from', 'sources', 'source voice changer mix'); add(s, 'Volume', 'volume', 'gain mute'); }
    if (!isMic(s.id)) add(s, 'Apps in this channel', 'apps');
    add(s, 'Own sound device', 'device');
  }
  for (const c of hello.app) add(by(homes[c.id] || 'look'), c.title, c.id, c.items.map(i => i.label + (i.list || []).map(o => ' ' + o.label)).join(' '));
  for (const [id, card, title, more] of [
    ['apps', 'rest', 'New apps go to', 'forget'], ['apps', 'listeners', 'Apps using your mic', ''], ['apps', 'list', 'Where apps play', 'channel routing not in the mixer'],
    ['devices', 'output', 'You listen on', 'headphones speakers output'], ['devices', 'mic', 'Your mic', 'microphone input'], ['devices', 'mic_out', 'Send mic to', 'cable'],
    ['devices', 'stream_out', 'Send stream mix to', 'obs cable'], ['devices', 'cards', "SiR Audio's own sound devices", 'quality bit depth sample rate khz bitrate'], ['look', 'accent', 'Accent colour', ''],
    ['look', 'device', 'This device', 'size keep the screen on export import'], ['mix', 'sides', 'Sides', 'left right balance'], ['mixer', 'master', 'Master', 'icon colour'], ['general', 'start', 'Start with Windows', ''],
  ]) add(by(id), title, card, more);
  return out;
}

function addChannel() {
  newcomers = new Set(everyone());
  send({ t: 'add' });
}
function addMic() {
  const g = hello.glyphs;
  if (state.mics.length >= hello.most_mics) return note(`${hello.most_mics} added mics is the most there can be`);
  const make = (from, changer) => { newcomers = new Set(everyone()); send({ t: 'addmic', from, changer }); };
  const own = det.app.devices.mic, others = det.app.inputs.filter(d => !own || d[0] !== own[0]);
  const pick = (title, changer) => others.length ? choice(title, others.map(d => ({ label: d[1], glyph: g.send, go: () => make('d:' + d[0], changer) }))) : note('Windows has no other microphone right now');
  choice('Add a mic', [
    { label: 'Voice changer that asks where to play', about: 'SiR Audio adds an output just for it, and what it plays there becomes the new mic. If you aren’t sure, start here.', glyph: g.changer, go: () => make('own', true) },
    { label: 'Voice changer with a microphone of its own', about: 'Passes that on, with the volume and effects here.', glyph: g.changer, go: () => pick('Its microphone', true) },
    { label: 'A second SiR Mic', about: 'With its own volume, mute and effects on top.', glyph: g.mic, go: () => make('sir', false) },
    { label: 'Another microphone', about: 'A second one that is plugged in, or a webcam’s.', glyph: g.send, go: () => pick('Which microphone', false) },
  ]);
}
/** A channel or mic that was just made here is opened. */
function greet() {
  if (!newcomers) return;
  const id = everyone().find(id => !newcomers.has(id));
  if (id) { newcomers = null; go(id, isAdded(id) ? '' : 'face'); }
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
  let old = null, mine = [];
  on(() => {
    const now = JSON.stringify(key());
    if (now === old) return;
    old = now;
    // What kept the former content up to date goes with it.
    parts = parts.filter(p => !mine.includes(p));
    const before = parts.length;
    box.replaceChildren(...[draw()].flat(3).filter(e => e != null));
    mine = parts.slice(before);
    mine.forEach(p => p());
  });
  return box;
}

const UNITS = {
  Percent: [v => Math.round(v * 100) + '%', .01], Decibels: [v => (v > 0 ? '+' : '') + v.toFixed(1) + ' dB', .1], Loudness: [v => Math.round(v) + ' dB', 1],
  Milliseconds: [v => Math.round(v) + ' ms', 1], Seconds: [v => v.toFixed(1) + ' s', .1],
};

/** Label, value and a slider. `log` spreads it out evenly to the ear. */
function knob({ label, get, set, min, max, step, show, usual, log, typed }) {
  const part = v => log ? Math.log(v / min) / Math.log(max / min) : (v - min) / (max - min);
  const back = t => { const v = log ? min * (max / min) ** t : min + t * (max - min); return clamp(Number((Math.round(v / step) * step).toFixed(3)), min, max); };
  let grip = null;
  const f = slide({
    label, get: () => grip === null ? part(get()) : grip,
    set: (t, down) => { grip = down ? t : null; set(back(t), down); },
    reset: usual === undefined ? undefined : () => set(usual, false),
  });
  const num = typed ? el('button.val.typed', { 'aria-label': `${label}: type a value`, onclick: act(() => typeIn(label, get(), v => set(clamp(v, min, max), false))) }) : el('span.val'), box = el('div.set.knob', {}, el('div.line', {}, el('span', {}, label), num), f);
  on(() => {
    const v = get();
    f.style.setProperty('--v', clamp(part(v), 0, 1));
    num.textContent = show(v);
    f.setAttribute('aria-valuenow', Math.round(part(v) * 100));
    f.setAttribute('aria-valuetext', show(v));
  });
  return box;
}

/** For an exact value. Takes 1k, 2.5 kHz and -3,5 dB too. */
function typeIn(label, now, go) {
  const box = el('input', { type: 'text', inputmode: 'decimal', enterkeyhint: 'done', 'aria-label': label, value: String(Math.round(now * 100) / 100), onkeydown: e => { if (e.key === 'Enter') use(); } });
  const use = () => {
    const m = /^\s*([+\-−]?\d*[.,]?\d+)\s*(k)?/i.exec(box.value);
    if (!m) return note('Type a number');
    closeSheet();
    go(parseFloat(m[1].replace(',', '.').replace('−', '-')) * (m[2] ? 1000 : 1));
  };
  sheet(label, el('div.pair2', {}, box, el('button.do.main', { onclick: use }, 'Use it')));
  box.focus();
  box.select();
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

const modeRow = id => pickRow('Equalizer', [{ id: false, label: 'Basic', hint: '10 bands to move freely, and three quick sliders.' }, { id: true, label: 'Advanced', hint: '32 bands to draw a curve with. The bands of Basic are kept.' }], () => current('mode ' + id, det[id].wide), v => { if (v !== det[id].wide) { hold('mode ' + id, v, false, v => ({ t: 'mode', id, v })); refresh(); } });

let band = 5;
function equalizer(id, kind) {
  if (det[id].wide) return wideEqualizer(id, kind);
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
  const gain = knob({ label: 'Gain', get: () => b()[3], set: (v, d) => setBand(id, band, { gain: v }, d), min: -FAR, max: FAR, step: .1, show: UNITS.Decibels[0], usual: 0, typed: true });
  on(() => { const off = !gains(b()); gain.classList.toggle('idle', off); gain.inert = off; });
  const detail = el('div.band', {},
    el('div.bandtop', {}, el('button.key', { onclick: turnTo(-1), 'aria-label': 'Band before' }, sign('left')), title, el('button.key', { onclick: turnTo(1), 'aria-label': 'Next band' }, sign('right')), kinds, lever('Band on', () => b()[0], v => setBand(id, band, { on: v }))),
    el('div.trio', {},
      knob({ label: 'Frequency', get: () => b()[2], set: (v, d) => setBand(id, band, { freq: v }, d), min: 20, max: 20000, step: 1, show: hz, log: true, typed: true }), gain,
      knob({ label: 'Width (Q)', get: () => b()[4], set: (v, d) => setBand(id, band, { q: v }, d), min: .2, max: 12, step: .01, show: v => v.toFixed(2), log: true, usual: 1, typed: true })));
  const preset = opener(() => ({ glyph: hello.glyphs.preset, label: find(id).preset || 'Flat', about: 'Preset' }), () => presets(id));
  const quick = c.items.filter(i => i.kind === 'slide').map(i => setting(id, i));
  const roomy = setting(id, c.items.find(i => i.key === 'eq.room'));
  on(() => { roomy.hidden = !val(id, 'eq.room'); });
  const wipe = () => { for (const k of [...held.keys()]) if (k.startsWith(`band ${id} `) || k.startsWith(`set ${id} eq.`)) held.delete(k); send({ t: 'reset', id, k: 'eq' }); };
  return box({ card: 'eq', glyph: c.glyph, title: c.title, hint: c.hint, full: true, keep: true, head: { get: eqOn, set: v => put(id, 'eq.on', v) } },
    modeRow(id), preset, plot, detail, el('div.trio.quick', {}, quick), roomy, resetRow(() => find(id).preset !== 'Flat', wipe, 'Back to flat'));
}

/** Gains of several of the 32 bands. While a finger draws, they are collected. */
let stroke = {};
function setGains(id, gains, down) {
  Object.assign(stroke, gains);
  const all = bandsOf(id);
  for (const n in gains) {
    const b = [...all[n]];
    b[3] = gains[n];
    b[0] = true;
    held.set(`band ${id} ${n}`, { sent: 0, timer: 0, v: b, down: false, until: Date.now() + (down ? 5000 : 500) });
  }
  hold('gains ' + id, stroke, down, v => ({ t: 'gains', id, v: Object.entries(v).map(([n, g]) => [Number(n), g]) }));
  if (!down) stroke = {};
  refresh();
}

const WIDE = 32;
const short = f => f >= 1000 ? Math.round(f / 10) / 100 + 'k' : String(Math.round(f * 2) / 2);
/** Which band was used last, which are chosen, and what dragging does. */
let wband = 18, chosen = new Set([18]), tool = 'move', zoomed = true, offset = -1;

function wideEqualizer(id, kind) {
  const c = cardOf(kind, 'eq'), eqOn = () => val(id, 'eq.on');
  const gains = b => hello.bands.find(k => k.id === b[1]).gain;
  const finger = matchMedia('(pointer: coarse)').matches, need = finger ? 44 : 20;
  const canvas = el('canvas', { 'aria-hidden': 'true' }), small = el('canvas', { 'aria-hidden': 'true' });
  const plot = el('div.plot.wide', {}, canvas), map = el('div.map', { 'aria-hidden': 'true' }, small);
  const L = 30, R = 8, T = 14, B = 22;
  const size = () => {
    const w = plot.clientWidth - L - R, fits = w / WIDE >= need, col = fits || !zoomed ? w / WIDE : need;
    // At first, the middle.
    if (offset < 0) offset = (col * WIDE - w) / 2;
    offset = clamp(offset, 0, Math.max(0, col * WIDE - w));
    return { w, h: plot.clientHeight - T - B, col, fits, off: offset };
  };
  const X = (r, n) => L + (n + .5) * r.col - r.off, Y = (r, db) => T + r.h * (.5 - clamp(db / FAR, -1.05, 1.05) / 2);
  const at = e => { const b = plot.getBoundingClientRect(), r = size(); return { n: clamp(Math.floor((e.clientX - b.left - L + r.off) / r.col), 0, WIDE - 1), db: Math.round(clamp((.5 - (e.clientY - b.top - T) / r.h) * 2 * FAR, -FAR, FAR) * 10) / 10 }; };
  const only = n => { wband = n; chosen = new Set([n]); };
  const range = (a, b) => { chosen = new Set(); for (let n = Math.min(a, b); n <= Math.max(a, b); n++) chosen.add(n); };
  const show = n => { const r = size(); offset = clamp(offset, (n + 1.5) * r.col - r.w, (n - .5) * r.col); };
  const shift = (by, from) => {
    const all = bandsOf(id), out = {};
    for (const n of chosen) if (gains(all[n])) out[n] = Math.round(clamp((from ? from[n][3] : all[n][3]) + by, -FAR, FAR) * 10) / 10;
    return out;
  };

  const knobs = det[id].bands.map((_, n) => {
    const k = el('button.grip', { role: 'slider', 'aria-valuemin': -FAR, 'aria-valuemax': FAR }, el('i'));
    drag(k, {
      start: e => {
        if (e.shiftKey) range(wband, n);
        else if (e.ctrlKey || e.metaKey) { chosen.has(n) && chosen.size > 1 ? chosen.delete(n) : chosen.add(n); wband = n; }
        else if (!chosen.has(n)) only(n);
        else wband = n;
        k.focus({ preventScroll: true });
        refresh();
        return { all: bandsOf(id), moved: false };
      },
      move: (g, dx, dy, e) => {
        if (viewer || (!g.moved && Math.hypot(dx, dy) < 5)) return;
        g.moved = true;
        g.last = shift(-dy / size().h * 2 * FAR, g.all);
        setGains(id, g.last, true);
      },
      end: g => { if (g.last) setGains(id, g.last, false); },
    });
    k.addEventListener('keydown', e => {
      const to = { ArrowLeft: n - 1, ArrowRight: n + 1, Home: 0, End: WIDE - 1 }[e.key], up = { ArrowUp: 1, ArrowDown: -1, PageUp: 6, PageDown: -6 }[e.key];
      const all = (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a', zero = e.key === 'Delete' || e.key === 'Backspace';
      if (to === undefined && !up && !all && !zero) return;
      e.preventDefault();
      if (to !== undefined) {
        const next = clamp(to, 0, WIDE - 1);
        if (e.shiftKey) { chosen.add(n); chosen.add(next); wband = next; } else only(next);
        show(next);
        refresh();
        knobs[next].focus({ preventScroll: true });
      } else if (all) { range(0, WIDE - 1); refresh(); }
      else if (!viewer) setGains(id, zero ? Object.fromEntries([...chosen].map(n => [n, 0])) : shift(up * (e.ctrlKey ? .1 : .5)), false);
    });
    return k;
  });
  plot.append(...knobs);

  // Next to the knobs: drawing, choosing, or moving along.
  let g = null;
  plot.addEventListener('pointerdown', e => {
    if (g || e.button || e.target.closest('.grip')) return;
    const a = at(e);
    g = { id: e.pointerId, x: e.clientX, from: offset, n: a.n, db: a.db, tool: viewer ? 'move' : tool, moved: false };
    try { plot.setPointerCapture(e.pointerId); } catch { /* fine */ }
    if (g.tool === 'draw') { only(a.n); if (gains(bandsOf(id)[a.n])) setGains(id, { [a.n]: a.db }, true); }
    if (g.tool === 'select') { wband = a.n; range(a.n, a.n); refresh(); }
  });
  plot.addEventListener('pointermove', e => {
    if (!g || e.pointerId !== g.id) return;
    const a = at(e);
    if (g.tool === 'draw') {
      // A quick stroke skips bands; they get what lies between.
      const out = {}, all = bandsOf(id), far = Math.abs(a.n - g.n);
      for (let k = far ? 1 : 0; k <= far; k++) { const n = g.n + Math.sign(a.n - g.n) * k; if (gains(all[n])) out[n] = Math.round((far ? g.db + (a.db - g.db) * k / far : a.db) * 10) / 10; }
      Object.assign(g, a);
      only(a.n);
      setGains(id, out, true);
    } else if (g.tool === 'select') { range(g.n, a.n); refresh(); }
    else if (g.moved || Math.abs(e.clientX - g.x) > 5) { g.moved = true; offset = Math.max(0, g.from + g.x - e.clientX); refresh(); }
  });
  const done = e => {
    if (!g || e.pointerId !== g.id) return;
    const was = g;
    g = null;
    if (was.tool === 'draw') return setGains(id, {}, false);
    if (was.tool === 'move' && !was.moved && e.type === 'pointerup') {
      only(was.n);
      // Too narrow for a finger: closer first.
      const r = size();
      if (!r.fits && !zoomed) { zoomed = true; offset = Math.max(0, (was.n + .5) * need - r.w / 2); }
      refresh();
    }
  };
  for (const t of ['pointerup', 'pointercancel']) plot.addEventListener(t, done);
  const jump = e => { const b = map.getBoundingClientRect(), r = size(); offset = Math.max(0, (e.clientX - b.left) / b.width * WIDE * r.col - r.w / 2); refresh(); };
  drag(map, { start: e => { jump(e); return {}; }, move: (_, x, y, e) => jump(e) });

  const fit = (c, box) => {
    const q = devicePixelRatio || 1, W = box.clientWidth, H = box.clientHeight;
    if (c.width !== Math.round(W * q) || c.height !== Math.round(H * q)) { c.width = Math.round(W * q); c.height = Math.round(H * q); }
    const g = c.getContext('2d');
    g.setTransform(q, 0, 0, q, 0, 0);
    g.clearRect(0, 0, W, H);
    return g;
  };
  const paint = () => {
    const r = size();
    if (r.w < 20 || !det[id].wide) return;
    const all = bandsOf(id), color = eqOn() ? find(id).color : palette.faint, curve = det[id].curve ? det[id].curve.db : [];
    const p = fit(canvas, plot), y = db => Y(r, db), x = n => X(r, n), look = det.app.graph;
    const line = (q, px, py) => curve.forEach((db, i) => { const a = [px((i + .5) / curve.length * WIDE - .5), py(db)]; i ? q.lineTo(...a) : q.moveTo(...a); });
    p.font = '500 11px Barlow, sans-serif';
    p.save();
    p.beginPath();
    p.rect(L - 6, 0, r.w + 10, plot.clientHeight);
    p.clip();
    p.fillStyle = p.strokeStyle = color;
    p.globalAlpha = .12;
    for (const n of chosen) p.fillRect(x(n) - r.col / 2, T, r.col, r.h);
    p.strokeStyle = palette.line;
    p.lineWidth = 1;
    for (const db of [-12, -6, 0, 6, 12]) { p.globalAlpha = db ? .5 : 1; p.beginPath(); p.moveTo(L, y(db)); p.lineTo(L + r.w, y(db)); p.stroke(); }
    p.textAlign = 'center';
    p.textBaseline = 'top';
    const every = Math.ceil(34 / r.col);
    all.forEach((b, n) => {
      p.globalAlpha = .4;
      p.beginPath(); p.moveTo(x(n), T); p.lineTo(x(n), T + r.h); p.stroke();
      const near = Math.abs(n - wband);
      p.globalAlpha = 1;
      p.fillStyle = near ? palette.faint : palette.text;
      const half = p.measureText(short(b[2])).width / 2;
      if ((!near || (near >= every && n % every === 0)) && x(n) - half >= L - 6 && x(n) + half <= L + r.w + 2) p.fillText(short(b[2]), x(n), T + r.h + 7);
      p.fillStyle = b[0] ? color : palette.faint;
      p.globalAlpha = .45;
      const top = y(gains(b) ? b[3] : 0), w = clamp(r.col * .2, 2, 6);
      p.fillRect(x(n) - w / 2, Math.min(top, y(0)), w, Math.abs(top - y(0)));
    });
    p.fillStyle = p.strokeStyle = color;
    if (look === 'Filled') { p.globalAlpha = .16; p.beginPath(); line(p, x, y); p.lineTo(x(WIDE - .5), y(0)); p.lineTo(x(-.5), y(0)); p.fill(); }
    p.globalAlpha = 1;
    p.lineWidth = 2;
    p.beginPath(); line(p, x, y); p.stroke();
    p.restore();
    p.fillStyle = palette.faint;
    p.textAlign = 'right';
    p.textBaseline = 'middle';
    for (const db of [-12, -6, 0, 6, 12]) p.fillText((db > 0 ? '+' : '') + db, L - 6, y(db));
    const tiny = !r.fits && !zoomed;
    plot.style.touchAction = tool === 'move' ? 'pan-y' : 'none';
    plot.classList.toggle('tiny', tiny || tool !== 'move');
    knobs.forEach((k, n) => {
      const b = all[n], a = x(n), c = y(gains(b) ? b[3] : 0);
      k.style.width = Math.max(r.col, tiny ? 0 : need) + 'px';
      k.style.left = a + 'px';
      k.style.top = c + 'px';
      k.firstChild.style.width = clamp(r.col * .72, 6, 26) + 'px';
      k.style.visibility = a < L - 2 || a > L + r.w + 2 ? 'hidden' : '';
      k.tabIndex = n === wband ? 0 : -1;
      k.classList.toggle('on', chosen.has(n));
      k.classList.toggle('pale', !b[0] || !eqOn());
      k.setAttribute('aria-label', `Band ${n + 1}, ${hz(b[2])}`);
      k.setAttribute('aria-valuenow', b[3]);
      k.setAttribute('aria-valuetext', `${b[3].toFixed(1)} dB`);
    });
    map.hidden = r.fits || !zoomed;
    if (!map.hidden) {
      const q = fit(small, map), W = map.clientWidth, H = map.clientHeight, all = r.col * WIDE;
      q.fillStyle = palette.raised;
      q.fillRect(r.off / all * W, 0, r.w / all * W, H);
      q.strokeStyle = color;
      q.lineWidth = 1.5;
      q.beginPath(); line(q, n => (n + .5) / WIDE * W, db => H * (.5 - clamp(db / FAR, -1, 1) * .42)); q.stroke();
    }
  };
  on(paint);
  new ResizeObserver(paint).observe(plot);

  const b = () => bandsOf(id)[wband], many = () => chosen.size > 1;
  const tools = pickRow('What dragging does', [{ id: 'move', label: 'Move', hint: finger ? 'Drag a knob up or down. Swipe beside the knobs to see other bands.' : 'Drag a knob up or down. Shift or Ctrl and a click choose several, and the arrow keys work too.' },
    { id: 'draw', label: 'Draw', hint: 'Drag across the graph to draw a curve.' }, { id: 'select', label: 'Select', hint: 'Drag across several bands, then use Move to move them together.' }], () => tool, v => { tool = v; refresh(); });
  const view = pickRow('How much to show', [{ id: false, label: 'All bands' }, { id: true, label: 'Closer' }], () => zoomed, v => { zoomed = v; if (v) { const r = size(); offset = Math.max(0, (wband + .5) * need - r.w / 2); } refresh(); });
  on(() => { view.hidden = size().fits; });
  const title = el('b'), turnTo = d => () => { only((wband + d + WIDE) % WIDE); show(wband); refresh(); };
  on(() => { title.textContent = many() ? `${chosen.size} bands` : `Band ${wband + 1}`; });
  const kinds = opener(() => ({ glyph: hello.glyphs.eq, label: hello.bands.find(k => k.id === b()[1]).label }), () => choice('Type of band', hello.bands.map(k => ({ label: k.label, glyph: hello.glyphs.eq, on: k.id === b()[1], go: () => setBand(id, wband, { kind: k.id }) }))));
  const lit = lever('Band on', () => b()[0], v => setBand(id, wband, { on: v }));
  const gain = knob({ label: 'Gain', get: () => b()[3], set: (v, d) => setGains(id, Object.fromEntries([...chosen].map(n => [n, v])), d), min: -FAR, max: FAR, step: .1, show: UNITS.Decibels[0], usual: 0, typed: true });
  const where = knob({ label: 'Frequency', get: () => b()[2], set: (v, d) => setBand(id, wband, { freq: v }, d), min: 16, max: 20000, step: 1, show: hz, log: true, typed: true });
  const width = knob({ label: 'Width (Q)', get: () => b()[4], set: (v, d) => setBand(id, wband, { q: v }, d), min: .2, max: 12, step: .01, show: v => v.toFixed(2), log: true, typed: true });
  on(() => {
    for (const e of [where, width, kinds, lit]) e.hidden = many();
    const off = !many() && !gains(b());
    gain.classList.toggle('idle', off);
    gain.inert = off;
  });
  const forget = () => { for (const k of [...held.keys()]) if (k.startsWith(`band ${id} `) || k === 'gains ' + id) held.delete(k); };
  const flat = button('undo', 'Reset band', () => { forget(); send({ t: 'flat', id, v: [...chosen] }); });
  on(() => { flat.lastChild.data = many() ? 'Reset these' : 'Reset band'; });
  const roomy = setting(id, c.items.find(i => i.key === 'eq.room')), hint = el('div.hint');
  on(() => {
    const k = det[id].curve;
    if (!k) return;
    const loud = k.room > -.05 && k.top > 6;
    hint.classList.toggle('warned', loud);
    hint.textContent = k.room < -.05 ? `Everything is ${(-k.room).toFixed(1)} dB quieter, so the highest point of the curve can’t distort.`
      : loud ? `Up to ${Math.round(k.top)} dB louder. Loud sounds will be squeezed by the limiter; Make room prevents that.` : `Highest point: ${k.top > 0 ? '+' : ''}${k.top.toFixed(1)} dB.`;
  });
  const preset = opener(() => ({ glyph: hello.glyphs.preset, label: find(id).preset || 'Flat', about: 'Preset' }), () => presets(id));
  return box({ card: 'eq', glyph: c.glyph, title: c.title, hint: '32 bands, a third of an octave apart.', full: true, keep: true, head: { get: eqOn, set: v => put(id, 'eq.on', v) } },
    modeRow(id), preset, tools, view, plot, map,
    el('div.band', {}, el('div.bandtop', {}, el('button.key', { onclick: turnTo(-1), 'aria-label': 'Band before' }, sign('left')), title, el('button.key', { onclick: turnTo(1), 'aria-label': 'Next band' }, sign('right')), kinds, lit), el('div.trio', {}, gain, where, width)),
    el('div.actions', {}, flat, button('undo', 'Reset all', () => { forget(); send({ t: 'reset', id, k: 'eq' }); }), button('copy', 'Copy from Basic', () => ask('Copy the sound of Basic?', 'The 32 bands are set anew to sound like the 10 of Basic.', 'Copy it', () => { forget(); send({ t: 'widen', id }); }))),
    roomy, hint);
}

// ---------------------------------------------------------------- Channels and the mic

/** Icon and colour, for a channel, the mic or Master. */
function face(of) {
  const own = of === 'mic' || of === 'master';
  return [marks(() => find(of), v => send({ t: 'color', id: of, v }), v => send({ t: 'icon', id: of, v })),
    own ? el('div.actions', {}, movers(of), button('undo', 'Use the usual ones again', () => { send({ t: 'icon', id: of, v: null }); send({ t: 'color', id: of, v: null }); })) : null];
}
function marks(now, setColor, setIcon) {
  const colours = el('div.chips.colours'), glyphs = el('div.icons');
  watch(colours, () => now().raw, () => hello.colors.map(c => {
    const o = JSON.stringify(c) === JSON.stringify(now().raw);
    const b = el('button.swatch' + (o ? '.on' : ''), { 'aria-pressed': String(o), 'aria-label': 'Colour ' + c.join(' '), onclick: act(() => setColor(c)) });
    b.style.setProperty('--s', rgb(c));
    return b;
  }));
  watch(glyphs, () => now().icon, () => hello.choices.map(([key, name, glyph]) => el('button' + (glyph === now().icon ? '.on' : ''), { 'aria-label': name, title: name, 'aria-pressed': String(glyph === now().icon), onclick: act(() => setIcon(key)) }, icon(glyph))));
  return [el('h3', {}, 'Colour'), colours, el('h3', {}, 'Icon'), glyphs];
}

function identity(id) {
  const name = el('input', { type: 'text', maxlength: 32, 'aria-label': 'Name', enterkeyhint: 'done', onchange: () => { const v = name.value.trim(); if (v && can()) send({ t: 'name', id, v }); else name.value = find(id).name; }, onkeydown: e => { if (e.key === 'Enter') name.blur(); } });
  on(() => { if (document.activeElement !== name) name.value = find(id).name; name.readOnly = viewer; });
  return box({ card: 'face', glyph: 'edit', title: 'Name, icon and colour' }, name, face(id), el('div.actions', {},
    movers(id),
    button('copy', 'Duplicate', () => { newcomers = new Set(everyone()); send({ t: 'copy', id }); }),
    button('remove', 'Remove', () => ask(`Remove ${find(id).name}?`, isAdded(id) ? 'Its settings are gone for good, and Windows loses that microphone. Apps that use it need another one.' : 'Its settings are gone for good. Its apps go to the channel for new apps.', 'Remove it', () => { go(wide ? 'mixer' : ''); send({ t: 'remove', id }); }), '.bad')));
}

const CARD_TEXT = { on: n => `In Windows as ${n}`, off: n => `${n} is in Windows while the mixer is on.`, coming: n => `Adding ${n} to Windows…`, failed: n => `Windows didn't take ${n}. The mixer works without it.`,
  lost: n => `${n} is gone from Windows. Bringing it back…`, turnedoff: n => `${n} is turned off in the sound settings of Windows on the PC.` };
function cardLine(id) {
  const c = det.app.cards[id];
  if (!det.app.cards_on) return ['info', 'Sound devices are turned off on the PC.'];
  if (!det.app.driver) return ['info', 'The sound device driver isn’t installed on the PC.'];
  if (!c) return ['warn', id === 'mic' ? 'SiR Mic is turned off, so apps can’t choose it. Turn it on in the app on the PC, on the Mic page.' : 'Turned off on the PC.'];
  return [c[1] === 'on' ? 'check' : ['failed', 'lost', 'turnedoff'].includes(c[1]) ? 'warn' : 'info', CARD_TEXT[c[1]](c[0])];
}
const statusLine = key => watch(el('div.status'), key, () => { const [g, t] = key(); return [icon(hello.glyphs[g]), el('span', {}, t)]; });

const ownCard = id => box({ card: 'device' + (id[0] === 'r' ? '-in' : ''), glyph: 'card', title: id[0] === 'r' ? 'Its output for a voice changer' : 'Own sound device', hint: id[0] === 'r' ? 'An output in Windows that goes only into this mic. Choose it in the voice changer. You don’t hear it unless “Hear yourself” is on.' : isAdded(id) ? 'What apps choose as their microphone to use this one.' : id === 'mic' ? 'Your treated voice as a microphone in Windows. Choose it in Discord, OBS and games.' : 'Its own output in Windows. Choose it in an app, and that app always plays into this channel.' }, statusLine(() => cardLine(id)), qualityRow(id));

const rateName = r => (det.app.quality.names.find(n => n[0] === r) || [r, r + ' Hz'])[1];
const qualityOf = k => (k && det.app.quality.own[k]) || det.app.quality.all;
const qualityName = q => `${q.bits}-bit, ${rateName(q.rate)}`;
/** Bit depth and sample rate of one of our devices, or without `k` of all. */
const qualityRow = k => opener(() => ({ glyph: hello.glyphs.quality, label: qualityName(qualityOf(k)), about: k ? det.app.quality.own[k] ? 'Quality, only for this one' : 'Quality, as all' : 'Quality of all that have none of their own' }), () => qualitySheet(k));
function qualitySheet(k) {
  const q = det.app.quality, now = { ...qualityOf(k) }, records = k === 'mic' || k === 'stream' || (k && k[0] === 'v');
  const body = el('div.inside');
  const draw = () => body.replaceChildren(
    el('h3', {}, 'Bit depth'), chips(q.bits.map(b => [b, b + '-bit']), now.bits, v => { now.bits = v; draw(); }),
    el('h3', {}, 'Sample rate'), chips(q.names.filter(n => records || n[0] !== q.speech), now.rate, v => { now.rate = v; draw(); }));
  draw();
  const use = v => { closeSheet(); send({ t: 'quality', k: k || null, v }); };
  sheet('Quality', el('div.hint', {}, '24-bit and 48 kHz is best for nearly everything. The mixer works at 48 kHz, so a higher rate adds no detail. After a change, the device is gone from Windows for a moment, and an app that was using it may need a restart.'),
    body, el('div.actions', {}, el('button.do.main', { onclick: () => use([now.bits, now.rate]) }, sign('check'), 'Use it'), k && q.own[k] ? el('button.do', { onclick: () => use(null) }, sign('undo'), 'As all') : null));
}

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

/** Steps for a voice changer, with a tick once they are done. */
function guide(id) {
  const m = mixOf(id), c = det.app.cards, name = k => c[k] ? c[k][0] : k[0] === 'r' ? `To SiR ${find(id).name}` : `SiR ${find(id).name}`, mic = name(id);
  const users = det.app.listeners.filter(a => a.mic === id && a.on).map(a => a.name).join(', ');
  const source = m.feeds.find(f => f.key.startsWith('d:'));
  const step = (n, done, text, now) => el('div.step2' + (done ? '.done' : ''), {}, el('b', {}, done ? sign('check') : String(n)), el('span.grow', {}, text, el('small', {}, now)));
  return box({ card: 'guide', glyph: 'changer', title: 'Setting up your voice changer', hint: 'Leave Discord until last. The ticks appear by themselves while the mixer is on.', full: true },
    step(1, false, 'In the voice changer, choose SiR Mic as its microphone or input.', `Never choose ${mic} there: it would hear itself.`),
    m.own ? step(2, !!m.players, `In the voice changer, choose ${name('r' + id.slice(1))} as its output or speaker.`, m.players ? `${m.players.join(', ')} plays into it.` : 'Nothing plays into it yet.')
      : step(2, !!source && !source.gone, 'Keep the voice changer’s own microphone under “Made from” below.', !source ? 'Add it under “Made from”.' : source.gone ? `${source.name} isn’t there. Start the voice changer.` : `${source.name} is connected.`),
    step(3, !!users, `In Discord, choose ${mic} as the input device, and turn off Discord’s own noise suppression if your voice sounds thin.`, users ? `${users} is using it.` : 'No app is using it yet.'),
    el('div.actions', {}, button('close', 'Hide this', () => send({ t: 'guide', id, v: false }))));
}

const mixOf = id => det.app.mics[id] || { feeds: [], more: [] };
function feedRow(id, f) {
  const now = () => mixOf(id).feeds.find(x => x.key === f.key) || f, key = `feed ${id} ${f.key}`;
  const get = () => current(key, now().v), off = () => current('m ' + key, now().m);
  const s = slide({ label: `Volume of ${f.name}`, get, reset: () => hold(key, 1, false, v => ({ t: 'feedlevel', id, from: f.key, v })), set: (v, down) => { hold(key, Math.round(v * 1000) / 1000, down, v => ({ t: 'feedlevel', id, from: f.key, v })); refresh(); } });
  const num = el('span.val'), i = icon(''), quiet = el('button.key', { onclick: act(() => toggle('m ' + key, off(), v => ({ t: 'feedmute', id, from: f.key, v }))) }, i);
  on(() => { const v = get(), m = off(); s.style.setProperty('--v', v); s.setAttribute('aria-valuenow', Math.round(v * 100)); num.textContent = m ? 'Muted' : percent(v); draw(i, hello.glyphs[m ? 'muted' : 'sound']); press(quiet, m, `Mute ${f.name}`); });
  return el('div.set.loud' + (f.gone ? '.warned' : ''), {}, el('div.grow', {}, el('div.line', {}, el('span', {}, icon(f.glyph), ' ', f.gone ? `${f.name} (unplugged)` : f.name), num), s), quiet,
    el('button.key', { 'aria-label': `Take ${f.name} away`, onclick: act(() => send({ t: 'feed', id, from: f.key, v: false })) }, sign('remove')));
}
const sources = id => box({ card: 'sources', glyph: 'voice', title: 'Made from', hint: 'One source or a mix of several. A mic can’t be made from itself, not even by way of another.', full: true },
  watch(el('div.feeds'), () => mixOf(id).feeds.map(f => [f.key, f.name, f.gone]), () => mixOf(id).feeds.length ? mixOf(id).feeds.map(f => feedRow(id, f)) : el('div.hint', {}, 'Nothing yet, so this mic is silent.')),
  el('div.actions', {}, button('add', 'Add a source', () => choice('Add a source', mixOf(id).more.map(([key, name, glyph, why]) => ({ label: name, about: why || '', glyph, go: () => why ? note(why) : send({ t: 'feed', id, from: key, v: true }) }))))));

function noiseCard(id, extra = []) {
  const key = id === 'mic' ? 'noise' : 'noise ' + id, now = () => (id === 'mic' ? state.mic : state.mics.find(m => m.id === id) || state.mic).noise;
  const strength = el('div.hint');
  on(() => {
    const a = val(id, 'denoise.amount');
    strength.textContent = a >= .995 ? 'No limit: nothing of the original sound is mixed back in.' : `Noise gets at most ${Math.round(-20 * Math.log10(Math.max(1 - a, 1e-6)))} dB quieter, because some of the original sound stays in.`;
  });
  const quick = pickRow('Preset', hello.noise.map(n => ({ id: n, label: n })), () => current(key, now()), v => {
    for (const k of [...held.keys()]) if (k.startsWith(`set ${id} denoise.`)) held.delete(k);
    hold(key, v, false, v => ({ t: 'noise', v, id }));
    refresh();
  });
  const noise = fromTable('voice', id, 'denoise', quick, extra);
  // Next to the slider it explains.
  noise.querySelector('.knob').append(strength);
  return noise;
}

function voicePage(id) {
  const gain = cardOf('voice', 'input').items[0], treated = el('div.hint', {}, 'SiR mics bring their own noise cancellation, so it isn’t done again for them. This is for other sources.');
  on(() => { treated.hidden = !mixOf(id).treated; });
  return [
    watch(el('div'), () => mixOf(id).loop, () => mixOf(id).loop ? el('div.status.warned', {}, icon(hello.glyphs.loop), el('span', {}, mixOf(id).loop)) : null),
    watch(el('div'), () => [mixOf(id).guide, mixOf(id).own, mixOf(id).players, mixOf(id).feeds.map(f => [f.key, f.gone]), det.app.listeners, det.app.cards, find(id) && find(id).name], () => mixOf(id).guide && find(id) ? guide(id) : null),
    sources(id), equalizer(id, 'voice'), columns(
      box({ card: 'volume', glyph: 'sound', title: 'Volume', hint: 'What apps hear.' }, volumeRow(id, 'Volume'), state.stream ? volumeRow('s:' + id, 'Volume for your stream') : null, setting(id, gain)),
      noiseCard(id, treated),
      ...['reduction', 'gate', 'compressor', 'smart', 'sidetone'].map(k => fromTable('voice', id, k)),
      listeners(id), ownCard(id), mixOf(id).own ? ownCard('r' + id.slice(1)) : null, identity(id)), resetAll(id)];
}

function micPage() {
  const id = 'mic', lvl = el('div.gatelevel', { 'aria-hidden': 'true' }, el('i'));
  gateBar = lvl;
  return [equalizer(id, 'voice'), columns( noiseCard(id),
    fromTable('voice', id, 'input', deviceRow('mic')),
    fromTable('voice', id, 'send', [deviceRow('mic_out'), volumeRow('mic', 'Volume'), state.stream ? volumeRow('s:mic', 'Volume for your stream') : null]),
    fromTable('voice', id, 'reduction'), fromTable('voice', id, 'gate', [], lvl), fromTable('voice', id, 'compressor'), fromTable('voice', id, 'smart'), fromTable('voice', id, 'sidetone'),
    listeners('mic'), ownCard(id), box({ card: 'face', glyph: 'edit', title: 'Icon and colour' }, face('mic'))), resetAll(id)];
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

const heardBy = of => det.app.listeners.filter(a => !of || (a.mic || 'mic') === of);
const listeners = of => box({ card: 'listeners', glyph: 'mic', title: 'Apps using your mic' }, watch(el('div.list'), () => heardBy(of), () => heardBy(of).length ? heardBy(of).map(a =>
  el('div.row' + (a.direct ? '.warned' : ''), {}, icon(hello.glyphs[a.direct ? 'warn' : 'mic']), el('span.grow', {}, a.name, el('small', {}, a.direct ? 'Uses the mic directly, so without your effects. Choose SiR Mic in that app.' : (a.on ? 'Listening now' : 'Open, but not listening') + (!of && a.mic && find(a.mic) ? `, through SiR ${find(a.mic).name}` : ''))))) : el('div.hint', {}, 'No app is using it right now.')));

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
      box({ card: 'cards', glyph: 'card', title: "SiR Audio's own sound devices", hint: 'One for every channel, in Windows while the mixer is on. Turn them on or off on the PC, and tap one to change its quality.' },
        qualityRow(''),
        watch(el('div.list'), () => [det.app.cards, det.app.cards_on, det.app.driver, det.app.quality, faces()], () => [...state.channels.map(c => [c.id, c.name, c.icon, rgb(c.color)]), ['mic', 'Mic', find('mic').icon, find('mic').color], ['stream', 'Stream mix', hello.glyphs.stream], ...state.mics.flatMap(m => [[m.id, m.name, m.icon, rgb(m.color)], ...mixOf(m.id).own ? [['r' + m.id.slice(1), 'To ' + m.name, hello.glyphs.changer, rgb(m.color)]] : []])].map(([id, name, glyph, color]) =>
          el('button.row', { c: color, onclick: act(() => qualitySheet(id)) }, icon(glyph), el('span.grow', {}, name, el('small', {}, cardLine(id)[1])), el('span.val', {}, qualityName(qualityOf(id)))))))),
  ];
}

// ---------------------------------------------------------------- Mixer

function mixerExtras() {
  const tile = el('div.tile.powertile'), made = MAKE.power({ kind: 'power' }, tile);
  on(() => made.update());
  setTimeout(() => made.fit());
  return columns(
    box({ card: 'power', glyph: 'power', title: 'Mixer' }, tile, el('div.actions', {}, button('add', 'Add a channel', addChannel), button('add', 'Add a mic', addMic))),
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
  watch(mine, () => [layout.look, layout.basic, (layout.pages || usual()).map(p => [p.name, p.tiles.length])], () => deviceLook());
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

const PAGES = { sounds: soundsPage, voices: voicesPage, mix: mixPage, apps: appsPage, mic: micPage, devices: devicesPage, look: lookPage, general: generalPage };

function buildPanel() {
  const top = main.scrollTop;
  gateBar = null;
  const at = where(), inner = /^(sound|voice):(\d+)$/.exec(at);
  waiting = !!at && (!det.app || !det.sounds || !det.voices || (isSound(at) && !det[at]));
  if (waiting) return main.replaceChildren(el('div.empty', {}, 'One moment…'));
  if (!at) {
    const n = navigation();
    on(n.update);
    main.replaceChildren(n.e);
  } else {
    const page = el('div.panel', {}, ...[(inner ? () => (inner[1] === 'sound' ? soundPage : voiceEditor)(+inner[2]) : PAGES[at] || (() => (isAdded(at) ? voicePage : channelPage)(at)))()].flat().filter(Boolean));
    if (isSound(at)) on(() => { const t = find(at); if (t) { page.style.setProperty('--c', t.color); page.style.setProperty('--ink-c', t.ink); } });
    main.replaceChildren(page);
  }
  parts.forEach(p => p());
  gather();
  main.scrollTop = top;
  lightUp();
}

begin();
