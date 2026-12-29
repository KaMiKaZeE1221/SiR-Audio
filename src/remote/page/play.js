'use strict';
// The soundboard and the voice changer: their pages, and what they add to the
// tiles. What plays and which voice is on always comes from the PC.

/** A sound, a board or a voice by its number, with everything a tile needs. */
function thing(kind, id) {
  const from = kind === 'voice' ? [...hello.ready, ...(det.voices ? det.voices.own : [])] : det.sounds ? kind === 'board' ? det.sounds.boards : det.sounds.boards.flatMap(b => b.sounds) : [];
  const it = from.find(o => o.id === id);
  if (!it) return null;
  return kind === 'board' ? { ...it, icon: hello.glyphs.board } : { ...it, raw: it.color, color: rgb(it.color), ink: inkOn(it.color) };
}
const OWN = 1000;
/** Colours come as numbers from the PC and as text from `thing`. */
const tint = c => typeof c === 'string' ? c : rgb(c);
/** What a sound or voice page is called, and the page above it. */
function inside() {
  const m = /^(sound|voice):(\d+)$/.exec(at);
  return m && thing(m[1], +m[2]);
}
const above = () => at.startsWith('sound:') ? 'sounds' : at.startsWith('voice:') ? 'voices' : '';

/** Something that was made here opens by itself once it is there. */
let awaited = null;
const numbers = kind => (kind === 'voice' ? det.voices.own : kind === 'board' ? det.sounds.boards : det.sounds.boards.flatMap(b => b.sounds)).map(o => o.id);
function expect(kind) { awaited = { kind, before: new Set(numbers(kind)), until: Date.now() + 5000 }; }
function newThings() {
  if (!awaited || !det.sounds || !det.voices) return;
  if (Date.now() > awaited.until) { awaited = null; return; }
  const id = numbers(awaited.kind).find(n => !awaited.before.has(n));
  if (id === undefined) return;
  const { kind } = awaited;
  awaited = null;
  if (kind === 'board') { boardNow = id; words = ''; build(); } else if (!simple() && !editing) setTimeout(() => go(`${kind}:${id}`));
}

// ---------------------------------------------------------------- Buttons that are pressed or held

/** What this page holds down right now. The PC lets go by itself if it doesn't
 *  hear of it for a moment, so a lost connection never leaves anything on. */
const gripped = new Map();
function letGo() {
  for (const [key, g] of gripped) { clearInterval(g.timer); g.e.classList.remove('down'); send({ t: 'let', k: g.k, id: g.id }); gripped.delete(key); }
}
addEventListener('blur', letGo);
addEventListener('visibilitychange', () => { if (document.hidden) letGo(); });

/** `held` says whether the button works by holding. That can change. */
function presses(e, k, id, held, tap) {
  const mine = {};
  const down = () => {
    if (viewer || gripped.has(mine)) return;
    send({ t: 'press', k, id });
    e.classList.add('down');
    gripped.set(mine, { e, k, id, timer: setInterval(() => send({ t: 'keep', k, id }), 400) });
    if (navigator.vibrate) navigator.vibrate(8);
  };
  const up = () => {
    const g = gripped.get(mine);
    if (!g) return;
    clearInterval(g.timer);
    gripped.delete(mine);
    e.classList.remove('down');
    send({ t: 'let', k, id });
  };
  e.addEventListener('pointerdown', ev => { if (!held() || ev.button) return; ev.preventDefault(); try { e.setPointerCapture(ev.pointerId); } catch { /* fine */ } down(); });
  for (const t of ['pointerup', 'pointercancel', 'lostpointercapture']) e.addEventListener(t, up);
  e.addEventListener('keydown', ev => { if (held() && (ev.key === ' ' || ev.key === 'Enter')) { ev.preventDefault(); if (!ev.repeat) down(); } });
  e.addEventListener('keyup', ev => { if (ev.key === ' ' || ev.key === 'Enter') up(); });
  e.addEventListener('blur', up);
  e.addEventListener('contextmenu', ev => { if (held()) ev.preventDefault(); });
  e.addEventListener('click', () => { if (held() || !can()) return; if (navigator.vibrate) navigator.vibrate(8); tap(); });
}

// ---------------------------------------------------------------- What plays

let playing = new Map(), silent = true;
function showPlaying(list) {
  if (!list && silent) return;
  playing = new Map(list || []);
  silent = !list;
  for (const e of main.querySelectorAll('[data-sound]')) lightPad(e);
  for (const e of main.querySelectorAll('[data-stop]')) e.classList.toggle('busy', !silent);
  if (nav) nav.update();
}
function lightPad(e) {
  const p = playing.get(+e.dataset.sound);
  e.classList.toggle('playing', p !== undefined);
  e.style.setProperty('--p', p === undefined ? 0 : p);
}
const seconds = s => s < 60 ? (s < 10 ? s.toFixed(1) : Math.round(s)) + ' s' : `${Math.floor(s / 60)}:${String(Math.round(s) % 60).padStart(2, '0')}`;

/** One big button for a sound. `open` is what it does instead while editing. */
function pad(s, open) {
  const e = el('button.pad', { c: tint(s.color), 'data-sound': s.id, 'aria-label': `${open ? 'Edit' : 'Play'} ${s.name}` },
    el('i.along'), icon(open ? hello.glyphs.edit : s.icon), el('span.padname', {}, s.name), el('small', {}, s.how === 'Hold' ? 'Hold' : seconds(s.s), s.repeat ? icon(hello.glyphs.loop) : null));
  if (open) e.addEventListener('click', open); else {
    e.classList.toggle('holds', s.how === 'Hold');
    presses(e, 'sound', s.id, () => s.how === 'Hold', () => send({ t: 'press', k: 'sound', id: s.id }));
  }
  lightPad(e);
  return e;
}
const stopAll = () => el('button.do.stop' + (silent ? '' : '.busy'), { 'data-stop': '', onclick: act(() => send({ t: 'hush' })) }, icon(hello.glyphs.stop), 'Stop all');

// ---------------------------------------------------------------- Soundboard

let boardNow = 0, words = '', changing = false;
const board = () => det.sounds.boards.find(b => b.id === boardNow) || det.sounds.boards[0];

/** Shows or hides the settings of the soundboard or the voice changer. */
const moreButton = k => simple() ? null : el('button.do' + (layout.more[k] ? '.on' : ''), { 'aria-pressed': String(layout.more[k]), title: layout.more[k] ? 'Only the big buttons' : 'Adding, editing and all settings', onclick: () => { layout.more = { ...layout.more, [k]: !layout.more[k] }; save(); build(); } }, icon(hello.glyphs.gear), layout.more[k] ? 'Hide settings' : 'Settings');

function soundsPage() {
  const full = !simple() && layout.more.sounds;
  if (!full) changing = false;
  const search = el('input', { type: 'search', placeholder: 'Search all boards', 'aria-label': 'Search all boards', value: words, oninput: () => { words = search.value; refresh(); } });
  const tabs = watch(el('div.boards', { role: 'tablist' }), () => [det.sounds.rev, board().id, words, changing], () => [
    ...det.sounds.boards.map(b => el('button.tab' + (b.id === board().id && !words ? '.on' : ''), { role: 'tab', 'aria-selected': b.id === board().id, onclick: () => {
      if (changing && b.id === board().id && !words) return boardSheet(b);
      boardNow = b.id; words = search.value = ''; refresh();
    } }, b.name, changing && b.id === board().id ? sign('edit') : null)),
    full ? el('button.tab', { 'aria-label': 'New board', onclick: act(() => nameSheet('New board', '', v => { expect('board'); send({ t: 'board', v }); })) }, sign('add')) : null,
  ]);
  const pads = watch(el('div.pads'), () => [det.sounds.rev, board().id, words, changing, viewer], () => {
    const w = words.toLowerCase().trim(), list = w ? det.sounds.boards.flatMap(b => b.sounds).filter(s => s.name.toLowerCase().includes(w)) : board().sounds;
    if (!list.length) return el('div.empty', {}, w ? 'No sound is called that.' : full ? 'No sounds here yet. Add MP3, M4A, OGG, WAV or FLAC files.' : simple() ? 'No sounds on this board yet.' : 'No sounds on this board yet. Press Settings to add some.');
    return list.map(s => pad(s, changing ? () => go('sound:' + s.id) : null));
  });
  const file = el('input', { type: 'file', multiple: true, hidden: true, accept: 'audio/*,.mp3,.m4a,.aac,.ogg,.oga,.opus,.wav,.flac', onchange: () => { const l = [...file.files]; file.value = ''; upload(l); } });
  const edit = full ? el('button.do', { onclick: act(() => { changing = !changing; refresh(); }) }, sign('edit'), 'Edit') : null;
  if (edit) on(() => press(edit, changing));
  const head = el('div.playbar', {}, search, stopAll(), full ? button('add', 'Add sounds', () => file.click(), '.main') : null, edit, moreButton('sounds'), file);
  const hint = el('div.hint', {}, 'Tap a sound to change it, or the open board to rename or remove it.');
  if (full) on(() => { hint.hidden = !changing; });
  return [head, tabs, full ? hint : null, pads, full ? columns(routeCard(), fromTable('app', 'app', 'sounds'), fromTable('app', 'app', 'duck')) : null];
}

function routeCard() {
  const name = document.createTextNode(''), key = k => `route ${board().id} ${k}`;
  const row = (k, label, get) => toggleRow(label, '', () => current(key(k), get()), v => { hold(key(k), v, false, v => ({ t: 'route', id: board().id, k, v })); refresh(); });
  const list = watch(el('div.inside'), () => [faces(), state.stream, board().id], () => [
    row('mic', 'Into SiR Mic, for everyone who hears it', () => board().to.mic),
    ...state.mics.map(m => row(m.id, `Into SiR ${m.name}`, () => board().to.mics.includes(m.id))),
    row('me', 'To you', () => board().to.me),
    state.stream ? row('stream', 'Into the stream mix', () => board().to.stream) : null,
  ]);
  const e = box({ card: 'route', glyph: 'send', title: 'Where this board plays', hint: 'For every sound on it, unless a sound has its own choice. Sounds skip noise cancellation, the gate and the voice changer.' }, el('h3', {}, name), list);
  on(() => { name.data = board().name; });
  return e;
}

function nameSheet(title, now, go) {
  const name = el('input', { type: 'text', maxlength: 24, value: now, placeholder: 'Name', 'aria-label': 'Name', enterkeyhint: 'done', onkeydown: e => { if (e.key === 'Enter') use(); } });
  const use = () => { const v = name.value.trim(); if (!v) return note('Give it a name first'); closeSheet(); go(v); };
  sheet(title, el('div.pair2', {}, name, el('button.do.main', { onclick: use }, 'Save')));
  name.focus();
}
function boardSheet(b) {
  if (!can()) return;
  const all = det.sounds.boards, i = all.findIndex(o => o.id === b.id), shift = d => () => { closeSheet(); send({ t: 'boardmove', id: b.id, to: i + d }); };
  choice(b.name, [
    { label: 'Rename', glyph: hello.glyphs.edit, stay: true, go: () => nameSheet('Rename the board', b.name, v => send({ t: 'board', id: b.id, v })) },
    ...i ? [{ label: 'Move left', glyph: hello.glyphs.left, go: shift(-1) }] : [],
    ...i < all.length - 1 ? [{ label: 'Move right', glyph: hello.glyphs.right, go: shift(1) }] : [],
    { label: all.length > 1 ? 'Remove the board' : 'Remove all its sounds', glyph: hello.glyphs.remove, stay: true, go: () => ask(`Remove ${b.name}?`, b.sounds.length ? `Its ${b.sounds.length} sounds go with it. The files you added them from stay where they are.` : 'It is empty.', 'Remove it', () => send({ t: 'boarddrop', id: b.id })) },
  ]);
}

/** One after the other, so the PC is never busy with more than one. */
async function upload(files) {
  if (!can() || !files.length) return;
  const to = board().id, failed = [];
  let done = 0;
  for (const f of files.slice(0, 50)) {
    note(`Adding ${f.name}…`, 0);
    let why = '';
    if (f.size > hello.upload) why = `It is larger than ${Math.round(hello.upload / 1048576)} MB. Add it on the PC.`;
    else if (!f.size) why = 'It is empty.';
    else try {
      const r = await fetch('/sound', { method: 'POST', body: f, headers: { 'x-name': encodeURIComponent(f.name.slice(-120)), 'x-board': String(to) } });
      if (!r.ok) why = (await r.json().catch(() => ({}))).why || "The PC didn't take it.";
    } catch { why = "The file didn't arrive."; }
    if (why) failed.push([f.name, why]); else done++;
  }
  quiet();
  if (!failed.length) return note(done === 1 ? 'Added' : `Added ${done} sounds`);
  sheet(done ? `Added ${done}, but not all` : 'Not added', el('div.list', {}, failed.map(([name, why]) => el('div.row', {}, sign('warn'), el('span.grow', {}, name, el('small', {}, why))))));
}

/** Decibels as a fader shows them: 100% changes nothing. */
const asLevel = db => 10 ** (db / 40);
function soundPage(id) {
  const s = () => thing('sound', id) || last, set = (k, v, down = false) => { hold(`sound ${id} ${k}`, v, down, v => ({ t: 'sound', id, k, v })); refresh(); };
  const val = k => current(`sound ${id} ${k}`, s()[k]);
  let last = thing('sound', id);
  on(() => { last = thing('sound', id) || last; });
  const name = nameBox(() => s().name, v => send({ t: 'sound', id, k: 'name', v }));
  const home = () => det.sounds.boards.find(b => b.sounds.some(o => o.id === id)) || board(), place = () => home().sounds.findIndex(o => o.id === id);
  const shift = d => () => send({ t: 'shift', id, board: home().id, to: clamp(place() + d, 0, home().sounds.length - 1) });
  const play = watch(el('div.pads.one'), () => [det.sounds.rev, viewer], () => pad(s()));
  const how = pickRow('When you press it', hello.hows.map(h => ({ id: h[0], label: h[1], hint: h[2] })), () => val('how'), v => set('how', v));
  const [min, max] = hello.gain, fade = (k, label) => knob({ label, get: () => val(k), set: (v, down) => set(k, v, down), min: 0, max: hello.fade, step: 50, show: v => v ? (v / 1000).toFixed(2) + ' s' : 'Off', usual: 0 });
  return tinted(s, [
    backRow('sounds', 'Soundboard', stopAll()),
    columns(
      box({ card: 'play', glyph: 'play', title: 'Try it', hint: 'Everyone on its board’s mics hears it too.' }, play),
      box({ card: 'how', glyph: 'keys', title: 'When you press it' }, how, toggleRow('Repeat until it is stopped', '', () => val('repeat'), v => set('repeat', v))),
      box({ card: 'level', glyph: 'sound', title: 'Volume and fades', hint: 'Cutting off the start or the end, a route of its own and shortcuts are on the PC.' },
        knob({ label: 'Volume', get: () => asLevel(val('gain')), set: (v, down) => set('gain', Math.round(400 * Math.log10(v)) / 10, down), min: asLevel(min), max: asLevel(max), step: .01, show: percent, usual: 1 }), fade('fade_in', 'Fade in'), fade('fade_out', 'Fade out')),
      box({ card: 'face', glyph: 'edit', title: 'Name, icon and colour' }, name, marks(s, v => send({ t: 'sound', id, k: 'color', v }), v => send({ t: 'sound', id, k: 'icon', v }))),
      box({ card: 'place', glyph: 'move', title: 'Where it is' }, opener(() => ({ glyph: hello.glyphs.board, label: home().name, about: 'Board' }), () => choice('Which board', det.sounds.boards.map(b => ({ label: b.name, glyph: hello.glyphs.board, on: b.id === home().id, go: () => { boardNow = b.id; send({ t: 'shift', id, board: b.id, to: b.sounds.length }); } })))),
        el('div.actions', {}, button('left', 'Earlier', shift(-1)), button('right', 'Later', shift(1)), button('copy', 'Duplicate', () => { expect('sound'); send({ t: 'twin', id }); }),
          button('remove', 'Remove', () => ask(`Remove ${s().name}?`, 'The file you added it from stays where it is.', 'Remove it', () => { go('sounds'); send({ t: 'drop', id }); }), '.bad')))),
  ]);
}

/** On a phone the way back is in the bar above. */
const backRow = (to, label, ...more) => el('div.playbar', {}, wide ? el('button.do', { onclick: () => go(to) }, sign('left'), label) : null, el('span.grow'), more);
function nameBox(get, set) {
  const name = el('input', { type: 'text', maxlength: 40, 'aria-label': 'Name', enterkeyhint: 'done', onchange: () => { const v = name.value.trim(); if (v && can()) set(v); else name.value = get(); }, onkeydown: e => { if (e.key === 'Enter') name.blur(); } });
  on(() => { if (document.activeElement !== name) name.value = get(); name.readOnly = viewer; });
  return name;
}
/** A page in the colour of what it is about. */
function tinted(of, body) {
  const e = el('div.tinted', {}, body);
  on(() => { e.style.setProperty('--c', of().color); e.style.setProperty('--ink-c', of().ink); });
  return e;
}

// ---------------------------------------------------------------- Voice changer

/** The mic whose voice is chosen here. */
let dressing = 'mic';
const wornBy = id => current('worn ' + id, (id === 'mic' ? state.mic : state.mics.find(m => m.id === id) || state.mic).worn);
function wear(id, v, on) {
  if (!can()) return;
  hold('worn ' + id, { on, id: v }, false, w => ({ t: 'worn', id, v: w.id, on: w.on }));
  if (navigator.vibrate) navigator.vibrate(8);
  refresh();
}
const micName = id => id === 'mic' ? 'SiR Mic' : 'SiR ' + ((find(id) || {}).name || 'Mic');

function voiceButton(v, open) {
  const e = el('button.pad.voicepad', { c: rgb(v.color), 'aria-label': open ? `Edit ${v.name}` : v.name }, icon(open ? hello.glyphs.edit : v.icon), el('span.padname', {}, v.name));
  e.style.setProperty('--ink-c', inkOn(v.color));
  if (open) e.addEventListener('click', open); else {
    const held = () => layout.held && dressing === 'mic';
    presses(e, 'voice', v.id, held, () => { const w = wornBy(dressing); wear(dressing, v.id, !(w.on && w.id === v.id)); });
    on(() => { const w = wornBy(dressing), now = w.on && w.id === v.id; press(e, now); e.classList.toggle('holds', held()); });
  }
  return e;
}

function wornCard() {
  const i = icon(''), name = el('b'), about = el('small');
  const now = () => { const w = wornBy(dressing); return { ...w, v: thing('voice', w.id) || hello.ready[0] }; };
  const e = el('div.worn', {}, el('div.badge', {}, i), el('div.grow', {}, name, about), lever('Voice changer', () => wornBy(dressing).on, v => wear(dressing, wornBy(dressing).id, v)));
  on(() => {
    const { on, v } = now();
    e.classList.toggle('on', on);
    e.style.setProperty('--c', tint(v.color));
    draw(i, v.icon);
    name.textContent = on ? v.name : 'Your own voice';
    about.textContent = on ? `Everyone on ${micName(dressing)} hears this voice.` : `Turns on as ${v.name}. Or tap a voice.`;
  });
  return e;
}
/** Playing the mic back to you, to hear what a voice does. */
function hearRow(id = dressing) {
  const key = `fx ${id} sidetone`;
  return toggleRow('Hear yourself', `Plays ${micName(id)} in your headphones.`, () => current(key, find(id).fx.sidetone), v => { hold(key, v, false, v => ({ t: 'fx', id, k: 'sidetone', v })); refresh(); });
}

function voicesPage() {
  const full = !simple() && layout.more.voices;
  if (!full) changing = false;
  if (dressing !== 'mic' && !find(dressing)) dressing = 'mic';
  const file = el('input', { type: 'file', hidden: true, onchange: async () => { const f = file.files[0]; file.value = ''; if (f) importVoice(f.size < 20000 ? await f.text() : ''); } });
  const edit = full ? el('button.do', { onclick: act(() => { changing = !changing; refresh(); }) }, sign('edit'), 'Edit') : null;
  if (edit) on(() => press(edit, changing));
  const mics = state.mics.length ? el('div.boards', { role: 'group', 'aria-label': 'For which mic' }, ['mic', ...state.mics.map(m => m.id)].map(id => {
    const dot = el('i.livedot'), b = el('button.tab', { onclick: () => { dressing = id; build(); } }, micName(id), dot);
    on(() => { press(b, dressing === id); dot.hidden = !wornBy(id).on; });
    return b;
  })) : null;
  const own = watch(el('div.pads'), () => [det.voices.rev, changing, dressing], () => det.voices.own.map(v => voiceButton(v, changing ? () => go('voice:' + v.id) : null)));
  const title = el('h3', {}, 'Yours');
  on(() => { title.hidden = own.hidden = !det.voices.own.length; });
  const ready = watch(el('div.pads'), () => [changing, dressing], () => hello.ready.map(v => voiceButton(v, changing ? () => go('voice:' + v.id) : null)));
  const holding = toggleRow('Only while held', 'A voice is on for as long as you hold its button.', () => layout.held, v => { layout.held = v; save(); refresh(); });
  return [
    wornCard(),
    simple() ? mics : el('div.playbar', {}, mics, el('span.grow'), full ? [button('add', 'New voice', () => { expect('voice'); send({ t: 'newvoice' }); }, '.main'), button('folder', 'Import', () => file.click()), edit, file] : null, moreButton('voices')),
    title, own, el('h3', {}, 'Ready-made'), ready,
    full ? el('section.box', { 'data-card': 'holding' }, hearRow(), dressing === 'mic' ? holding : null) : null,
  ];
}

const showPart = p => v => {
  if (p.key === 'low_cut' && v <= 25 || p.key === 'high_cut' && v >= 19000 || p.unit === 'Part' && v < .005) return 'Off';
  if (p.unit === 'Part') return percent(v);
  if (p.unit === 'Semitones') return Math.abs(v) < .05 ? '0' : (v > 0 ? '+' : '') + v.toFixed(1);
  if (p.unit === 'Hz') return v >= 1000 ? (v / 1000).toFixed(1) + ' kHz' : (v < 20 ? v.toFixed(1) : Math.round(v)) + ' Hz';
  return p.unit === 'Ms' ? Math.round(v) + ' ms' : (v > 0 ? '+' : '') + v.toFixed(1) + ' dB';
};
const STEP = { Part: .01, Semitones: .1, Hz: .1, Ms: 1, Db: .1 };

/** Comparing: the voice as it was when its page was opened, and the new one while
 *  the old one is listened to. */
let compared = null;
const sendVoice = (id, fx) => { for (const k of [...held.keys()]) if (k.startsWith(`voice ${id} `)) { clearTimeout(held.get(k).timer); held.delete(k); } send({ t: 'voice', id, k: 'fx', v: fx }); };
/** The new one comes back when the page is left. */
function endCompare(id) {
  if (!compared || compared.id === id) return;
  if (compared.aside) sendVoice(compared.id, compared.aside);
  compared = null;
}
addEventListener('visibilitychange', () => { if (document.hidden && compared && compared.aside) { sendVoice(compared.id, compared.aside); compared.aside = null; refresh(); } });

const fileOf = v => ({ kind: 'SiR Audio voice', name: v.name, icon: v.key, color: v.raw, fx: v.fx });
function importVoice(text) {
  let v = null;
  try { v = JSON.parse(text); } catch { /* said below */ }
  if (!v || typeof v !== 'object' || v.kind !== 'SiR Audio voice') return note("That file isn't a SiR Audio voice");
  expect('voice');
  send({ t: 'newvoice', v: { kind: v.kind, name: String(v.name).slice(0, 40), icon: String(v.icon).slice(0, 30), color: v.color, fx: v.fx } });
}

function voiceEditor(id) {
  let last = thing('voice', id);
  const v = () => last, own = id >= OWN, locked = () => !own || !!(compared && compared.aside);
  on(() => { last = thing('voice', id) || last; });
  if (own && !(compared && compared.id === id)) compared = { id, old: last.fx, aside: null };
  const val = k => current(`voice ${id} ${k}`, v().fx[k]);
  const set = (k, x, down = false) => { if (locked()) return; hold(`voice ${id} ${k}`, x, down, x => ({ t: 'voice', id, k, v: x })); refresh(); };
  const changed = () => compared && (compared.aside || JSON.stringify(v().fx) !== JSON.stringify(compared.old));
  const cards = hello.voiceparts.map(g => {
    const body = g.parts.flatMap(p => {
      const k = knob({ label: p.label, get: () => val(p.key), set: (x, down) => set(p.key, x, down), min: p.min, max: p.max, step: STEP[p.unit], show: showPart(p), usual: p.usual, log: p.log });
      k.title = p.hint;
      return p.key !== 'robot' ? [k] : [k, pickRow('What the robot hums', [{ id: 'Hum', label: 'One note' }, { id: 'Chord', label: 'Chord' }], () => val('carrier'), x => set('carrier', x)), toggleRow('The robot follows your melody', '', () => val('follow'), x => set('follow', x))];
    });
    const e = box({ card: g.name, glyph: g.glyph, title: g.name, hint: g.about }, body), inner = e.querySelector('.inside');
    on(() => { inner.classList.toggle('idle', locked()); inner.inert = locked(); });
    return e;
  });
  const using = () => { const w = wornBy('mic'); return w.on && w.id === id; };
  const use = el('button.do.main', { onclick: act(() => wear('mic', id, !using())) });
  on(() => { use.replaceChildren(sign(using() ? 'power' : 'play'), using() ? 'Turn it off' : 'Use this voice'); });
  const copy = label => button('copy', label, () => { expect('voice'); send({ t: 'newvoice', from: id }); }, own ? '' : '.main');
  const old = !own ? null : pickRow('Compare', [{ id: true, label: 'A: before' }, { id: false, label: 'B: now' }], () => !!compared.aside, a => {
    if (a === !!compared.aside) return;
    if (a) { compared.aside = v().fx; sendVoice(id, compared.old); } else { sendVoice(id, compared.aside); compared.aside = null; }
    refresh();
  });
  const back = own ? button('undo', 'Undo changes', () => { compared.aside = null; sendVoice(id, compared.old); refresh(); }) : null;
  if (own) on(() => { const c = !!changed(); old.classList.toggle('idle', !c); old.inert = back.disabled = !c; });
  return tinted(v, [
    backRow('voices', 'Voices', use),
    own ? el('section.box.comparing', { 'data-card': 'compare' }, old, back, hearRow('mic'))
      : el('section.box.comparing', { 'data-card': 'compare' }, el('p', {}, 'Ready-made voices stay as they are. Make a copy to change anything.'), copy('Make my own copy'), hearRow('mic')),
    columns(cards, own ? box({ card: 'face', glyph: 'edit', title: 'Name, icon and colour' }, nameBox(() => v().name, x => send({ t: 'voice', id, k: 'name', v: x })), marks(v, x => send({ t: 'voice', id, k: 'color', v: x }), x => send({ t: 'voice', id, k: 'icon', v: x })), el('div.actions', {},
      copy('Duplicate'), button('save', 'Save as a file', () => {
        const url = URL.createObjectURL(new Blob([JSON.stringify(fileOf(v()), null, 2)], { type: 'application/json' }));
        el('a', { href: url, download: v().name.replace(/[^\p{L}\p{N} _-]/gu, '') + '.sirvoice' }).click();
        setTimeout(() => URL.revokeObjectURL(url), 5000);
      }), button('remove', 'Remove', () => ask(`Remove ${v().name}?`, 'It is gone for good. Save it as a file first if you may want it back.', 'Remove it', () => { compared = null; go('voices'); send({ t: 'voicedrop', id }); }), '.bad'))) : null),
  ]);
}

// ---------------------------------------------------------------- As tiles, and in Basic

/** Whether this device shows the two pages in Basic mode. */
const basicChoice = () => el('div.chips', {}, [['sounds', 'Soundboard'], ['voices', 'Voice changer']].map(([k, label]) =>
  el('button' + (layout.basic[k] ? '.on' : ''), { 'aria-pressed': String(layout.basic[k]), onclick: () => { layout.basic = { ...layout.basic, [k]: !layout.basic[k] }; save(); refresh(); } }, label)));

function pickThing(kind, now, use) {
  const list = kind === 'voice' ? [...det.voices.own, ...hello.ready] : kind === 'board' ? det.sounds.boards : det.sounds.boards.flatMap(b => b.sounds.map(s => ({ ...s, about: b.name })));
  if (!list.length) return note('There are no sounds yet. Add some on the Soundboard page.');
  choice(kind === 'voice' ? 'Which voice' : `Which ${kind}`, list.map(o => ({ label: o.name, about: o.about, glyph: o.icon || hello.glyphs.board, color: o.color && rgb(o.color), on: o.id === now, go: () => use(o.id) })));
}

Object.assign(MAKE, {
  sound(spec, box) {
    let how = '';
    const b = big(box, () => {});
    b.e.dataset.sound = spec.num;
    b.e.prepend(el('i.along'));
    presses(b.e, 'sound', spec.num, () => how === 'Hold', () => send({ t: 'press', k: 'sound', id: spec.num }));
    lightPad(b.e);
    return { fit: b.fit, update(s) { how = s.how; b.e.classList.toggle('holds', how === 'Hold'); b.set(s.icon, s.name, how === 'Hold' ? 'Hold' : seconds(s.s)); b.i.style.color = s.color; } };
  },
  board(spec, box) {
    const name = el('div.name'), pads = el('div.pads'), e = el('div.in.boardtile', {}, name, pads);
    let old = '';
    box.append(e);
    return { update(b) {
      name.textContent = b.name;
      const now = [det.sounds.rev, viewer].join();
      if (now === old) return;
      old = now;
      pads.replaceChildren(...(b.sounds.length ? b.sounds.map(s => pad(s)) : [el('div.hint', {}, 'No sounds here yet')]));
    } };
  },
  stop(spec, box) {
    const b = big(box, act(() => send({ t: 'hush' })));
    b.e.dataset.stop = '';
    b.e.classList.toggle('busy', !silent);
    return { fit: b.fit, update() { b.set(hello.glyphs.stop, 'Stop all', 'Sounds'); } };
  },
  voice(spec, box) {
    const b = big(box, () => {});
    const now = () => { const w = wornBy('mic'); return w.on && w.id === spec.num; };
    presses(b.e, 'voice', spec.num, () => !!spec.held, () => wear('mic', spec.num, !now()));
    b.e.classList.toggle('holds', !!spec.held);
    return { fit: b.fit, update(v) { b.set(v.icon, v.name, now() ? 'On' : spec.held ? 'Hold' : 'Off'); b.i.style.color = v.color; press(b.e, now()); } };
  },
  changer(spec, box) {
    const b = big(box, () => { const w = wornBy('mic'); wear('mic', w.id, !w.on); });
    return { fit: b.fit, update() {
      const w = wornBy('mic'), v = thing('voice', w.id) || thing('voice', 1);
      box.style.setProperty('--c', v.color);
      b.set(w.on ? v.icon : hello.glyphs.changer, w.on ? v.name : 'Voice changer', w.on ? 'On' : `Off · ${v.name}`);
      press(b.e, w.on);
    } };
  },
});
